// Receives one file: decrypt, store at its offset, acknowledge, ask for what
// is missing, then check the whole-file SHA-256 (docs/design/09-api-and-data-flow.md §6.4).

import type { Bytes } from '../../lib/bytes';
import { toHex } from '../../lib/hex';
import { openChunk, openFileDone } from '../crypto';
import type { DataChunk, FileDone, FileId } from '../protocol';
import { AckBatcher } from './ack-batcher';
import { ChunkBitmap, type ChunkRange } from './bitmap';
import { chunkLength } from './chunker';
import { createSha256 } from './hasher';
import { frameFor, type ChunkStore, type FramePort } from './ports';
import { RECEIVER_TUNING, type ReceiverTuning } from './tuning';

export interface IncomingFile {
  fileId: FileId;
  size: number;
  chunkSize: number;
  totalChunks: number;
  /** Who sends it; feedback is addressed there. */
  ownerPeerId: number;
}

export type ReceiverState = 'waiting_key' | 'receiving' | 'verifying' | 'verified' | 'failed';

export interface ReceiverDeps {
  file: IncomingFile;
  store: ChunkStore;
  port: Pick<FramePort, 'sendControl'>;
  /** A bitmap restored from IndexedDB after a reload. */
  bitmap?: ChunkBitmap;
  tuning?: Partial<ReceiverTuning>;
  onProgress?(received: number, state: ReceiverState): void;
}

export class ReceiverEngine {
  private readonly bitmap: ChunkBitmap;
  private readonly tuning: ReceiverTuning;
  private readonly acks: AckBatcher;
  private fileKey: CryptoKey | null = null;
  private pending: DataChunk[] = [];
  private pendingBytes = 0;
  private expectedSha256: Bytes | null = null;
  private highestSeen: number;
  private quietTimer: ReturnType<typeof setTimeout> | undefined;
  private state: ReceiverState = 'waiting_key';

  constructor(private readonly deps: ReceiverDeps) {
    this.bitmap = deps.bitmap ?? new ChunkBitmap(deps.file.totalChunks);
    this.highestSeen = this.bitmap.highest();
    this.tuning = { ...RECEIVER_TUNING, ...deps.tuning };
    this.acks = new AckBatcher(this.tuning, (ranges) => {
      this.sendAck(ranges);
    });
  }

  get currentState(): ReceiverState {
    return this.state;
  }

  /** The bitmap to persist for resume. */
  snapshot(): Bytes {
    return this.bitmap.toBytes();
  }

  /** KEY_WRAP arrived and unwrapped; chunks held until now are processed. */
  async setFileKey(fileKey: CryptoKey): Promise<void> {
    if (this.fileKey !== null) {
      return;
    }
    this.fileKey = fileKey;
    this.setState('receiving');
    const held = this.pending;
    this.pending = [];
    this.pendingBytes = 0;
    for (const chunk of held) {
      await this.onChunk(chunk);
    }
    this.armQuietTimer();
  }

  async onChunk(chunk: DataChunk): Promise<void> {
    if (this.fileKey === null) {
      this.hold(chunk);
      return;
    }
    const index = chunk.chunk_index;
    if (
      this.state !== 'receiving' ||
      index >= this.deps.file.totalChunks ||
      this.bitmap.has(index)
    ) {
      return;
    }
    this.highestSeen = Math.max(this.highestSeen, index);
    this.armQuietTimer();
    const opened = await openChunk(this.fileKey, chunk, this.deps.file.totalChunks);
    const { size, chunkSize } = this.deps.file;
    // A chunk that fails authentication stays missing and is asked for again.
    if (!opened.ok || opened.value.length !== chunkLength(index, size, chunkSize)) {
      return;
    }
    await this.deps.store.write(index * chunkSize, opened.value);
    if (this.bitmap.set(index)) {
      this.acks.add(index);
      this.report();
    }
  }

  async onFileDone(done: FileDone): Promise<void> {
    if (this.fileKey === null || this.state !== 'receiving') {
      return;
    }
    const opened = await openFileDone(this.fileKey, done);
    if (opened.ok) {
      this.expectedSha256 = opened.value;
      this.armQuietTimer();
    }
  }

  /**
   * After a reconnect: ask for the holes known so far. What lies ahead still
   * comes live; if the live phase ended meanwhile, the owner answers with
   * FILE_DONE and the rest is asked for then.
   */
  async resume(): Promise<void> {
    if (this.state === 'receiving') {
      await this.sendResume(
        this.expectedSha256 === null ? this.holesBehind() : this.bitmap.missing(),
      );
      this.armQuietTimer();
    }
  }

  dispose(): void {
    clearTimeout(this.quietTimer);
    this.acks.dispose();
  }

  private hold(chunk: DataChunk): void {
    // Chunks can overtake KEY_WRAP; beyond the cap they are dropped and resent later.
    if (this.pendingBytes + chunk.sealed.length <= this.tuning.pendingMaxBytes) {
      this.pending.push(chunk);
      this.pendingBytes += chunk.sealed.length;
    }
  }

  private armQuietTimer(): void {
    clearTimeout(this.quietTimer);
    const done = this.expectedSha256 !== null;
    const delay = done ? this.tuning.quietAfterDoneMs : this.tuning.stallMs;
    this.quietTimer = setTimeout(() => void this.onQuiet(), delay);
  }

  private async onQuiet(): Promise<void> {
    if (this.state !== 'receiving') {
      return;
    }
    if (this.expectedSha256 === null) {
      // Lagging or lost chunks: ask for holes behind the newest chunk seen;
      // the rest is still coming live. Complete without FILE_DONE: an empty
      // request asks the owner to send FILE_DONE again.
      const behind = this.holesBehind();
      if (behind.length > 0 || this.bitmap.complete) {
        await this.sendResume(behind);
      }
    } else if (this.bitmap.complete) {
      await this.verify(this.expectedSha256);
      return;
    } else {
      await this.sendResume(this.bitmap.missing());
    }
    this.quietTimer = setTimeout(() => void this.onQuiet(), this.tuning.stallMs);
  }

  private holesBehind(): ChunkRange[] {
    return this.bitmap.missing().filter(([start]) => start < this.highestSeen);
  }

  private async verify(expected: Bytes): Promise<void> {
    this.setState('verifying');
    this.acks.flush();
    const hasher = await createSha256();
    const { size, chunkSize, totalChunks } = this.deps.file;
    for (let index = 0; index < totalChunks; index += 1) {
      hasher.update(
        await this.deps.store.read(index * chunkSize, chunkLength(index, size, chunkSize)),
      );
    }
    const ok = toHex(hasher.digest()) === toHex(expected);
    const body = { file_id: this.deps.file.fileId, ok };
    await this.deps.port.sendControl(this.frame({ type: 'FILE_VERIFIED', body }));
    this.setState(ok ? 'verified' : 'failed');
  }

  private sendAck(ranges: ChunkRange[]): void {
    const body = { file_id: this.deps.file.fileId, ranges };
    void this.deps.port.sendControl(this.frame({ type: 'CHUNK_ACK', body }));
  }

  private sendResume(missing: ChunkRange[]): Promise<void> {
    const body = { file_id: this.deps.file.fileId, missing };
    return this.deps.port.sendControl(this.frame({ type: 'RESUME_REQUEST', body }));
  }

  private frame(message: Parameters<typeof frameFor>[1]): Bytes {
    return frameFor(this.deps.file.ownerPeerId, message);
  }

  private setState(state: ReceiverState): void {
    this.state = state;
    this.report();
  }

  private report(): void {
    this.deps.onProgress?.(this.bitmap.count, this.state);
  }
}
