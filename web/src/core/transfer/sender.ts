// Sends one file to its targets: broadcast once, then resend what each
// target reports missing (docs/design/09-api-and-data-flow.md §6.2).

import type { Bytes } from '../../lib/bytes';
import { sealChunk, sealFileDone, wrapFileKey } from '../crypto';
import type { FileId } from '../protocol';
import { ChunkBitmap, type ChunkRange } from './bitmap';
import type { ChunkSource } from './chunker';
import { createSha256 } from './hasher';
import { frameFor, type FramePort } from './ports';
import { ResendQueue } from './resend-queue';
import { RESENDS_PER_LIVE_CHUNK } from './tuning';
import { Wakeup } from './wakeup';

const BROADCAST = 0;

export interface OutgoingFile {
  fileId: FileId;
  totalChunks: number;
  /** `targets` of FILE_ANNOUNCE. */
  targets: readonly number[];
}

/** Where the owner was before a reload. */
export interface SenderCheckpoint {
  /** Chunks below this were broadcast already: they are hashed again, not sent. */
  liveSent: number;
  targets: ReadonlyMap<number, TargetState>;
}

/** Where a target is; the file is settled when no target is `pending` or `receiving`. */
export type TargetState = 'pending' | 'receiving' | 'verified' | 'failed' | 'rejected' | 'gone';

export interface SenderProgress {
  liveSent: number;
  targets: ReadonlyMap<number, { state: TargetState; acked: number }>;
}

export interface SenderDeps {
  file: OutgoingFile;
  source: ChunkSource;
  port: FramePort;
  fileKey: CryptoKey;
  ownerPeerId: number;
  checkpoint?: SenderCheckpoint;
  /** Pair key shared with a target (host–member `pair_key`). */
  pairKeyOf(peerId: number): CryptoKey | undefined;
  onProgress?(progress: SenderProgress): void;
}

interface Target {
  state: TargetState;
  acked: ChunkBitmap;
}

export class SenderEngine {
  private readonly targets = new Map<number, Target>();
  private readonly resends: ResendQueue;
  private readonly wakeup = new Wakeup();
  private liveSent = 0;
  private sha256: Bytes | null = null;

  constructor(private readonly deps: SenderDeps) {
    const { totalChunks, targets } = deps.file;
    for (const peerId of targets) {
      const state = deps.checkpoint?.targets.get(peerId) ?? 'pending';
      this.targets.set(peerId, { state, acked: new ChunkBitmap(totalChunks) });
    }
    this.liveSent = deps.checkpoint?.liveSent ?? 0;
    this.resends = new ResendQueue(totalChunks);
  }

  /** Broadcasts every chunk, then serves resends until every target has settled. */
  async run(signal: AbortSignal): Promise<void> {
    await this.broadcast(signal);
    await this.serveResends(signal);
  }

  /** The live phase: every chunk once, in order, then FILE_DONE. */
  async broadcast(signal: AbortSignal): Promise<void> {
    const alreadySent = this.liveSent;
    const hasher = await createSha256();
    for (let index = 0; index < this.deps.file.totalChunks; index += 1) {
      if (signal.aborted) {
        return;
      }
      const plaintext = await this.deps.source.read(index);
      hasher.update(plaintext);
      if (index >= alreadySent) {
        await this.sendChunk(index, plaintext, BROADCAST);
        this.liveSent = index + 1;
        this.report();
        await this.drainResends(RESENDS_PER_LIVE_CHUNK);
      }
    }
    if (!signal.aborted) {
      this.sha256 = hasher.digest();
      await this.sendFileDone(BROADCAST);
    }
  }

  /** After the live phase: resends on request until every target has settled. */
  async serveResends(signal: AbortSignal): Promise<void> {
    // A function call, so the compiler does not keep `aborted` narrowed to false across awaits.
    const aborted = () => signal.aborted;
    while (!aborted() && !this.isSettled()) {
      await this.drainResends(Number.POSITIVE_INFINITY);
      if (this.resends.isEmpty && !this.isSettled()) {
        await this.wakeup.wait(signal);
      }
    }
  }

  /** The live phase is over: FILE_DONE went out. */
  get liveDone(): boolean {
    return this.sha256 !== null;
  }

  /**
   * After the owner reconnected: KEY_WRAP and FILE_DONE may have been lost
   * with the old connection. Both are safe to receive twice.
   */
  async resume(): Promise<void> {
    for (const [peerId, { state }] of this.targets) {
      if (state === 'receiving') {
        await this.accept(peerId);
      }
    }
    // Targets that have not answered yet are part of the picture too.
    this.report();
  }

  /**
   * FILE_ACCEPT: give the target the file key; it subscribes and resumes from
   * there. A target that lost the KEY_WRAP accepts again.
   */
  async accept(peerId: number): Promise<void> {
    const target = this.targets.get(peerId);
    const pairKey = this.deps.pairKeyOf(peerId);
    const open = target?.state === 'pending' || target?.state === 'receiving';
    if (target === undefined || !open || pairKey === undefined) {
      return;
    }
    target.state = 'receiving';
    const direction = { owner: this.deps.ownerPeerId, target: peerId };
    const body = await wrapFileKey(this.deps.fileKey, pairKey, this.deps.file.fileId, direction);
    await this.deps.port.sendControl(frameFor(peerId, { type: 'KEY_WRAP', body }));
    // Accepted after the live phase: nothing else would tell it to ask for chunks.
    await this.sendFileDone(peerId);
    this.report();
  }

  reject(peerId: number): void {
    this.settle(peerId, 'rejected');
  }

  chunkAck(peerId: number, ranges: readonly ChunkRange[]): void {
    const target = this.targets.get(peerId);
    if (target === undefined) {
      return;
    }
    for (const [start, end] of ranges) {
      for (let i = start; i < end; i += 1) {
        target.acked.set(i);
      }
    }
    this.report();
  }

  /** RESUME_REQUEST; an empty `missing` asks for FILE_DONE again. */
  resumeRequest(peerId: number, missing: readonly ChunkRange[]): void {
    if (this.targets.get(peerId)?.state === 'receiving') {
      this.resends.add(peerId, missing);
      this.wakeup.notify();
    }
  }

  verified(peerId: number, ok: boolean): void {
    this.settle(peerId, ok ? 'verified' : 'failed');
  }

  /** The target left the room for good (not a reconnect within the grace period). */
  targetGone(peerId: number): void {
    this.settle(peerId, 'gone');
  }

  private settle(peerId: number, state: TargetState): void {
    const target = this.targets.get(peerId);
    if (target === undefined) {
      return;
    }
    target.state = state;
    this.resends.remove(peerId);
    this.report();
    this.wakeup.notify();
  }

  /** No target is waiting to accept or still receiving. */
  isSettled(): boolean {
    return [...this.targets.values()].every(
      (t) => t.state !== 'pending' && t.state !== 'receiving',
    );
  }

  private async drainResends(budget: number): Promise<void> {
    for (let sent = 0; sent < budget; sent += 1) {
      const next = this.resends.next();
      if (next === null) {
        break;
      }
      // Same nonce, same ciphertext: re-reading and re-encrypting is enough.
      await this.sendChunk(next.index, await this.deps.source.read(next.index), next.peerId);
    }
    if (this.sha256 !== null) {
      for (const peerId of this.resends.takeDrained()) {
        await this.sendFileDone(peerId);
      }
    }
  }

  private async sendChunk(index: number, plaintext: Bytes, peerId: number): Promise<void> {
    const { fileId, totalChunks } = this.deps.file;
    const position = { fileId, chunkIndex: index, totalChunks };
    const body = await sealChunk(this.deps.fileKey, position, plaintext);
    await this.deps.port.sendData(frameFor(peerId, { type: 'DATA_CHUNK', body }));
  }

  private async sendFileDone(peerId: number): Promise<void> {
    if (this.sha256 === null) {
      return;
    }
    const body = await sealFileDone(this.deps.fileKey, this.deps.file.fileId, this.sha256);
    await this.deps.port.sendControl(frameFor(peerId, { type: 'FILE_DONE', body }));
  }

  private report(): void {
    const targets = new Map(
      [...this.targets].map(([peerId, t]) => [peerId, { state: t.state, acked: t.acked.count }]),
    );
    this.deps.onProgress?.({ liveSent: this.liveSent, targets });
  }
}
