// One file this device sends: its engine, saved progress and end.

import { Coalescer } from '../../lib/coalesce';
import { ChunkHashes } from '../storage/chunk-hashes';
import { deleteTransfer, saveTransfer, type OutgoingTransfer } from '../storage/transfers';
import { blobChunkSource, type ChunkSource } from '../transfer/chunker';
import type { FramePort } from '../transfer/ports';
import { SenderEngine, type SenderProgress } from '../transfer/sender';
import { ACCEPT_WAIT_MS } from '../transfer/tuning';
import type { FileEvent } from './file-events';
import type { ManifestEntry } from './manifest';
import { StartGate } from './start-gate';

const SAVE_INTERVAL_MS = 1000;
const REPORT_INTERVAL_MS = 200;

export interface OutgoingFileDeps {
  db: IDBDatabase;
  port: FramePort;
  ownPeerId: number;
  pairKeyOf(peerId: number): CryptoKey | undefined;
  emit(event: FileEvent): void;
  /** Time to broadcast: the targets that accepted have the file key. */
  onReady(): void;
  /** No target is left. `complete` is false if FILE_DONE never went out. */
  onSettled(complete: boolean): void;
}

export class OutgoingFile {
  readonly engine: SenderEngine;
  private readonly gate: StartGate;
  private readonly stopper = new AbortController();
  private progress: SenderProgress | null = null;
  private settled = false;
  private readonly saver = new Coalescer(SAVE_INTERVAL_MS, () => this.save());
  private readonly reporter = new Coalescer(REPORT_INTERVAL_MS, () => this.report());

  constructor(
    readonly record: OutgoingTransfer,
    file: Blob,
    fileKey: CryptoKey,
    private readonly deps: OutgoingFileDeps,
  ) {
    this.gate = new StartGate({
      waitMs: ACCEPT_WAIT_MS,
      start: () => {
        deps.onReady();
      },
      onWaiting: () => {
        deps.emit({ type: 'send_waiting', fileId: record.file_id, startsInMs: ACCEPT_WAIT_MS });
      },
    });
    if (record.live_sent > 0) {
      // Under way before a reload: nobody is waited for any more.
      this.gate.skip();
    }
    this.engine = new SenderEngine({
      file: {
        fileId: record.file_id,
        totalChunks: record.total_chunks,
        targets: [...record.targets.keys()],
      },
      source: checkedSource(
        blobChunkSource(file, record.chunk_size),
        new ChunkHashes(deps.db, record.file_id),
      ),
      port: deps.port,
      fileKey,
      ownerPeerId: deps.ownPeerId,
      checkpoint: { liveSent: record.live_sent, targets: record.targets },
      pairKeyOf: (peerId) => deps.pairKeyOf(peerId),
      onProgress: (progress) => {
        this.onProgress(progress);
      },
    });
  }

  get signal(): AbortSignal {
    return this.stopper.signal;
  }

  /** Broadcast without waiting for targets that have not answered. */
  startNow(): void {
    this.gate.skip();
  }

  save(): Promise<void> {
    return this.settled || this.signal.aborted
      ? Promise.resolve()
      : saveTransfer(this.deps.db, { ...this.record, updated_at: Date.now() });
  }

  /** Stops sending but keeps the record, so a reload can continue. */
  async suspend(): Promise<void> {
    this.gate.close();
    await this.saver.flush();
    this.stopper.abort();
  }

  /** Stops sending for good. */
  async discard(): Promise<void> {
    this.settled = true;
    this.gate.close();
    this.stopper.abort();
    await deleteTransfer(this.deps.db, this.record.room_code, this.record.file_id);
  }

  private onProgress(progress: SenderProgress): void {
    if (this.settled) {
      return;
    }
    this.progress = progress;
    this.record.live_sent = progress.liveSent;
    this.record.targets = new Map([...progress.targets].map(([id, t]) => [id, t.state]));
    this.reporter.request();
    this.saver.request();
    if (this.engine.isSettled()) {
      void this.reporter.flush();
      void this.discard();
      this.deps.onSettled(this.engine.liveDone);
    } else {
      this.gate.update([...this.record.targets.values()]);
    }
  }

  private report(): Promise<void> {
    if (this.progress !== null) {
      const { liveSent: sent, targets } = this.progress;
      const fileId = this.record.file_id;
      this.deps.emit({ type: 'send_progress', fileId, sent, targets: new Map(targets) });
    }
    return Promise.resolve();
  }
}

/** Reads that a nonce has never covered, or that match what it covered. */
function checkedSource(source: ChunkSource, hashes: ChunkHashes): ChunkSource {
  return {
    async read(index) {
      const plaintext = await source.read(index);
      await hashes.check(index, plaintext);
      return plaintext;
    },
  };
}

export function manifestEntry(record: OutgoingTransfer): ManifestEntry {
  const { file_id, name, size, mime, last_modified, chunk_size, total_chunks } = record;
  return { file_id, name, size, mime, last_modified, chunk_size, total_chunks };
}
