// One accepted file: its chunk file, engine and saved progress.

import { Coalescer } from '../../lib/coalesce';
import { openChunkFile, type ChunkFile, type OpfsDirectory } from '../storage/opfs';
import { saveBitmap, saveTransfer, type IncomingTransfer } from '../storage/transfers';
import { ChunkBitmap } from '../transfer/bitmap';
import type { FramePort } from '../transfer/ports';
import { ReceiverEngine, type ReceiverState } from '../transfer/receiver';
import type { ReceiverTuning } from '../transfer/tuning';
import type { FileEvent } from './file-events';

const SAVE_INTERVAL_MS = 1000;
const REPORT_INTERVAL_MS = 200;

export interface IncomingFileDeps {
  db: IDBDatabase;
  root: OpfsDirectory;
  port: FramePort;
  tuning?: Partial<ReceiverTuning>;
  emit(event: FileEvent): void;
  /** The SHA-256 check ran and FILE_VERIFIED went out; the chunk file is closed. */
  onFinished(ok: boolean): void;
}

export class IncomingFile {
  readonly engine: ReceiverEngine;
  private closed = false;
  private readonly saver = new Coalescer(SAVE_INTERVAL_MS, () => this.saveProgress());
  private readonly reporter = new Coalescer(REPORT_INTERVAL_MS, () => this.report());
  private received = 0;
  private state: ReceiverState = 'waiting_key';

  private constructor(
    readonly record: IncomingTransfer,
    private readonly chunks: ChunkFile,
    private readonly deps: IncomingFileDeps,
  ) {
    this.engine = new ReceiverEngine({
      file: {
        fileId: record.file_id,
        size: record.size,
        chunkSize: record.chunk_size,
        totalChunks: record.total_chunks,
        ownerPeerId: record.owner_peer_id,
      },
      store: chunks,
      // Once the session has ended there is nobody left to answer.
      port: { sendControl: (frame) => deps.port.sendControl(frame).catch(() => undefined) },
      bitmap: new ChunkBitmap(record.total_chunks, record.bitmap),
      ...(deps.tuning === undefined ? {} : { tuning: deps.tuning }),
      onProgress: (received, state) => {
        this.onProgress(received, state);
      },
    });
  }

  /** Opens the chunk file; continues where the record left off. */
  static async open(record: IncomingTransfer, deps: IncomingFileDeps): Promise<IncomingFile> {
    const { room_code, file_id, size, file_key } = record;
    const chunks = await openChunkFile(deps.root, room_code, file_id, size);
    const file = new IncomingFile(record, chunks, deps);
    if (file_key !== null) {
      await file.engine.setFileKey(file_key);
    }
    return file;
  }

  async setFileKey(fileKey: CryptoKey): Promise<void> {
    if (this.record.file_key === null) {
      this.record.file_key = fileKey;
      await saveTransfer(this.deps.db, this.record);
      await this.engine.setFileKey(fileKey);
    }
  }

  /** Saves progress and releases the chunk file. */
  async close(): Promise<void> {
    if (!this.closed) {
      this.engine.dispose();
      await this.saver.flush();
      this.closed = true;
      this.chunks.close();
    }
  }

  private onProgress(received: number, state: ReceiverState): void {
    this.received = received;
    this.state = state;
    this.saver.request();
    this.reporter.request();
    if (state === 'verified' || state === 'failed') {
      void this.reporter.flush();
      void this.close().then(() => {
        this.deps.onFinished(state === 'verified');
      });
    }
  }

  private async saveProgress(): Promise<void> {
    if (!this.closed) {
      this.chunks.flush();
      this.record.bitmap = this.engine.snapshot();
      const { room_code, file_id, bitmap } = this.record;
      await saveBitmap(this.deps.db, room_code, file_id, bitmap);
    }
  }

  private report(): Promise<void> {
    const { received, state } = this;
    this.deps.emit({ type: 'receive_progress', fileId: this.record.file_id, received, state });
    return Promise.resolve();
  }
}
