// The files others send to this device: offers, storage, resume and the
// final check (docs/design/09-api-and-data-flow.md §6.4).

import type { Bytes } from '../../lib/bytes';
import { unwrapFileKey } from '../crypto';
import type { DataChunk, FileDone, FileId, KeyWrap, Limits, Message } from '../protocol';
import { freeBytes, type OpfsDirectory } from '../storage/opfs';
import { forgetTransfer } from '../storage/retention';
import { saveTransfer, type IncomingTransfer } from '../storage/transfers';
import { ChunkBitmap } from '../transfer/bitmap';
import { frameFor } from '../transfer/ports';
import type { ReceiverTuning } from '../transfer/tuning';
import type { FileFailure } from './file-events';
import type { FilesDeps } from './files-deps';
import { IncomingFile } from './incoming-file';
import { fileInfo, openFiles, type ManifestEntry } from './manifest';

export interface IncomingDeps extends FilesDeps {
  root: OpfsDirectory;
  /** The room's, from ROOM_JOINED: what an honest sender keeps to. */
  limits: Pick<Limits, 'chunk_size' | 'max_file_size' | 'max_files_per_room'>;
  freeBytes?: () => Promise<number | null>;
  tuning?: Partial<ReceiverTuning>;
}

export class IncomingFiles {
  private readonly records = new Map<FileId, IncomingTransfer>();
  /** Accepted files that are not finished yet. */
  private readonly active = new Map<FileId, IncomingFile>();
  /** Our last answer per file, repeated when it may have been lost. */
  private readonly answers = new Map<FileId, Message>();

  constructor(private readonly deps: IncomingDeps) {}

  /** Files from before a reload. */
  async restore(records: readonly IncomingTransfer[]): Promise<void> {
    for (const record of records) {
      const fileId = record.file_id;
      this.records.set(fileId, record);
      this.deps.emit({ type: 'file_offered', from: record.owner_peer_id, file: fileInfo(record) });
      if (record.state === 'receiving') {
        this.answers.set(fileId, accepted(fileId));
        // Before opening, so the UI does not take it for a new offer.
        const received = new ChunkBitmap(record.total_chunks, record.bitmap).count;
        const state = 'waiting_key' as const;
        this.deps.emit({ type: 'receive_progress', fileId, received, state });
        await this.open(record);
      } else if (record.state === 'verified') {
        this.answers.set(fileId, checked(fileId, true));
        const saved = record.saved_at !== undefined;
        this.deps.emit({ type: 'file_received', fileId, saved });
      }
    }
  }

  async onManifest(from: number, sealed: Bytes): Promise<void> {
    const pairKey = this.deps.pairKeyOf(from);
    if (pairKey === undefined) {
      return;
    }
    const direction = { owner: from, target: this.deps.ownPeerId };
    const files = await openFiles(pairKey, direction, sealed);
    for (const entry of files.ok ? files.value : []) {
      const known = this.records.get(entry.file_id);
      if (known === undefined) {
        if (this.acceptable(from, entry)) {
          await this.offered(from, entry);
        }
      } else if (known.owner_peer_id === from) {
        // The owner repeats files it has no answer for: ours was lost.
        await this.repeatAnswer(entry.file_id);
      }
    }
  }

  /** The user wants the file; `false` if it cannot be stored here. */
  async accept(fileId: FileId): Promise<boolean> {
    const record = this.records.get(fileId);
    if (record?.state !== 'offered') {
      return false;
    }
    record.state = 'receiving';
    if (!(await this.fits(record.size)) || !(await this.tryOpen(record))) {
      await this.refuse(record, 'insufficient_storage');
      return false;
    }
    await saveTransfer(this.deps.db, record);
    await this.answer(record, accepted(fileId));
    return true;
  }

  async reject(fileId: FileId): Promise<void> {
    const record = this.records.get(fileId);
    if (record?.state === 'offered') {
      await this.drop(record);
      const body = { file_id: fileId, reason: 'user' as const };
      await this.answer(record, { type: 'FILE_REJECT', body });
    }
  }

  /** Stops receiving a file and deletes what arrived. */
  async cancel(fileId: FileId): Promise<void> {
    const record = this.records.get(fileId);
    if (record?.state === 'receiving') {
      await this.drop(record);
      const body = { file_id: fileId, reason: 'user' };
      await this.answer(record, { type: 'CANCEL', body });
    }
  }

  async onKeyWrap(from: number, wrap: KeyWrap): Promise<void> {
    const file = this.activeFrom(from, wrap.file_id);
    const pairKey = this.deps.pairKeyOf(from);
    if (file === undefined || pairKey === undefined) {
      return;
    }
    const direction = { owner: from, target: this.deps.ownPeerId };
    const key = await unwrapFileKey(wrap, pairKey, direction);
    if (key.ok) {
      await file.setFileKey(key.value);
    } else if (key.error === 'unsupported_wrap_alg' && file.record.file_key === null) {
      await this.refuse(file.record, 'unsupported');
    }
    // A wrap that fails to open came from someone without our pair key (the
    // relay): dropping it keeps the file waiting for the owner's real one.
  }

  async onChunk(from: number, chunk: DataChunk): Promise<void> {
    await this.activeFrom(from, chunk.file_id)?.engine.onChunk(chunk);
  }

  async onFileDone(from: number, done: FileDone): Promise<void> {
    const file = this.activeFrom(from, done.file_id);
    if (file !== undefined) {
      await file.engine.onFileDone(done);
    } else if (this.records.get(done.file_id)?.owner_peer_id === from) {
      // Finished here, but the owner still waits for FILE_VERIFIED.
      await this.repeatAnswer(done.file_id);
    }
  }

  /** CANCEL from the owner, or from the relay (peer 0) when a quota is reached. */
  async onCancel(from: number, fileId: FileId, reason: string): Promise<void> {
    const record = this.records.get(fileId);
    const open = record?.state === 'offered' || record?.state === 'receiving';
    if (record === undefined || !open || (from !== 0 && from !== record.owner_peer_id)) {
      return;
    }
    await this.drop(record);
    this.deps.emit(
      from === 0
        ? { type: 'file_failed', fileId, reason: 'quota' }
        : { type: 'file_cancelled', fileId, by: from, reason },
    );
  }

  /** We reconnected: repeat what may have been lost and ask for missed chunks. */
  async onRejoined(): Promise<void> {
    for (const fileId of [...this.answers.keys()]) {
      const file = this.active.get(fileId);
      if (file === undefined || file.record.file_key === null) {
        await this.repeatAnswer(fileId);
      } else {
        await file.engine.resume();
      }
    }
  }

  async suspend(): Promise<void> {
    for (const file of this.active.values()) {
      await file.close();
    }
  }

  private async offered(from: number, entry: ManifestEntry): Promise<void> {
    const record: IncomingTransfer = {
      ...entry,
      direction: 'in',
      room_code: this.deps.roomCode,
      owner_peer_id: from,
      file_key: null,
      bitmap: new ChunkBitmap(entry.total_chunks).toBytes(),
      state: 'offered',
      updated_at: Date.now(),
    };
    this.records.set(entry.file_id, record);
    await saveTransfer(this.deps.db, record);
    this.deps.emit({ type: 'file_offered', from, file: fileInfo(entry) });
  }

  /**
   * The relay checks sizes only in FILE_ANNOUNCE, which an encrypted MANIFEST
   * need not match: a sender could otherwise offer files no room allows,
   * or so many that holding them uses up this device's memory.
   */
  private acceptable(from: number, entry: ManifestEntry): boolean {
    const { chunk_size, max_file_size, max_files_per_room } = this.deps.limits;
    let fromSender = 0;
    for (const record of this.records.values()) {
      fromSender += record.owner_peer_id === from ? 1 : 0;
    }
    return (
      entry.chunk_size === chunk_size &&
      entry.size <= max_file_size &&
      fromSender < max_files_per_room
    );
  }

  private async fits(size: number): Promise<boolean> {
    const free = await (this.deps.freeBytes ?? freeBytes)();
    return free === null || free >= size;
  }

  private tryOpen(record: IncomingTransfer): Promise<boolean> {
    return this.open(record).then(
      () => true,
      () => false,
    );
  }

  private async open(record: IncomingTransfer): Promise<void> {
    const { db, root, port, tuning } = this.deps;
    const file = await IncomingFile.open(record, {
      db,
      root,
      port,
      ...(tuning === undefined ? {} : { tuning }),
      emit: (event) => {
        this.deps.emit(event);
      },
      onFinished: (ok) => void this.finished(record, ok),
    });
    this.active.set(record.file_id, file);
  }

  private async finished(record: IncomingTransfer, ok: boolean): Promise<void> {
    const fileId = record.file_id;
    this.active.delete(fileId);
    if (ok) {
      record.state = 'verified';
      // The chunks are stored decrypted: the key would only be something to steal.
      record.file_key = null;
      await saveTransfer(this.deps.db, record);
      this.deps.emit({ type: 'file_received', fileId, saved: false });
    } else {
      await this.drop(record);
      this.deps.emit({ type: 'file_failed', fileId, reason: 'hash_mismatch' });
    }
    this.answers.set(fileId, checked(fileId, ok));
  }

  private async refuse(
    record: IncomingTransfer,
    reason: Extract<FileFailure, 'insufficient_storage' | 'unsupported'>,
  ): Promise<void> {
    const fileId = record.file_id;
    await this.drop(record);
    this.deps.emit({ type: 'file_failed', fileId, reason });
    await this.answer(record, { type: 'FILE_REJECT', body: { file_id: fileId, reason } });
  }

  /** Deletes chunks and the stored record; the id stays known for this session. */
  private async drop(record: IncomingTransfer): Promise<void> {
    const fileId = record.file_id;
    record.state = 'failed';
    this.answers.delete(fileId);
    const file = this.active.get(fileId);
    this.active.delete(fileId);
    await file?.close();
    const { db, root, roomCode } = this.deps;
    await forgetTransfer(db, root, roomCode, fileId);
  }

  private activeFrom(from: number, fileId: FileId): IncomingFile | undefined {
    const file = this.active.get(fileId);
    return file?.record.owner_peer_id === from ? file : undefined;
  }

  private answer(record: IncomingTransfer, message: Message): Promise<void> {
    this.answers.set(record.file_id, message);
    return this.repeatAnswer(record.file_id);
  }

  private async repeatAnswer(fileId: FileId): Promise<void> {
    const message = this.answers.get(fileId);
    const owner = this.records.get(fileId)?.owner_peer_id;
    if (message !== undefined && owner !== undefined) {
      // Fails only once the session has ended: nobody is left to tell.
      await this.deps.port.sendControl(frameFor(owner, message)).catch(() => undefined);
    }
  }
}

function accepted(fileId: FileId): Message {
  return { type: 'FILE_ACCEPT', body: { file_id: fileId } };
}

function checked(fileId: FileId, ok: boolean): Message {
  return { type: 'FILE_VERIFIED', body: { file_id: fileId, ok } };
}
