// The files this device sends in a room: announce, MANIFEST, then one live
// broadcast at a time (docs/design/09-api-and-data-flow.md §6.1).

import { generateFileKey, openFileKeyFromStorage, sealFileKeyForStorage } from '../crypto';
import type { ControlBody, FileId, Message } from '../protocol';
import { ChunkHashes, SourceChangedError } from '../storage/chunk-hashes';
import { storageKey } from '../storage/sessions';
import { deleteTransfer, type OutgoingTransfer } from '../storage/transfers';
import { blobChunkSource, chunkCount } from '../transfer/chunker';
import { frameFor } from '../transfer/ports';
import { TransportClosedError } from '../transport';
import { Announcer } from './announcer';
import type { FilesDeps } from './files-deps';
import { fileInfo, MANIFEST_MAX_FILES, safeFileName, safeMime, sealFiles } from './manifest';
import { manifestEntry, OutgoingFile } from './outgoing-file';

/** Replies from a target, always about one file. */
export type Feedback = Extract<
  Message,
  { type: 'FILE_ACCEPT' | 'FILE_REJECT' | 'CHUNK_ACK' | 'RESUME_REQUEST' | 'FILE_VERIFIED' }
>;

export class OutgoingFiles {
  private readonly files = new Map<FileId, OutgoingFile>();
  /** Files from before a reload, until the user picks them again. */
  private readonly detached = new Map<FileId, OutgoingTransfer>();
  private readonly announcer: Announcer;
  /** Ends when the last queued live broadcast does. */
  private liveQueue: Promise<void> = Promise.resolve();

  constructor(private readonly deps: FilesDeps) {
    this.announcer = new Announcer((message) => deps.send(0, message));
  }

  /** Offers `files` to `targets`; each refused file is reported on its own. */
  async offer(files: readonly File[], targets: readonly number[], chunkSize: number) {
    const announced = await Promise.all(files.map((f) => this.announce(f, targets, chunkSize)));
    const accepted = announced.filter((f) => f !== null);
    for (const peerId of targets) {
      await this.sendManifest(peerId, accepted);
    }
  }

  private async announce(
    file: File,
    targets: readonly number[],
    chunkSize: number,
  ): Promise<OutgoingFile | null> {
    const total = chunkCount(file.size, chunkSize);
    const layout = { size: file.size, chunk_size: chunkSize, total_chunks: total };
    const name = safeFileName(file.name);
    const answer = await this.announcer.announce({ ...layout, targets: [...targets] });
    if (!answer.ok) {
      this.deps.emit({ type: 'file_refused', name, ...answer.error });
      return null;
    }
    const fileId = answer.value;
    const fileKey = await generateFileKey();
    const { db, roomCode } = this.deps;
    const record: OutgoingTransfer = {
      direction: 'out',
      room_code: roomCode,
      file_id: fileId,
      name,
      mime: safeMime(file.type),
      last_modified: file.lastModified,
      ...layout,
      sealed_file_key: await sealFileKeyForStorage(fileKey, await storageKey(db), fileId),
      targets: new Map(targets.map((peerId) => [peerId, 'pending'])),
      live_sent: 0,
      updated_at: Date.now(),
    };
    const outgoing = this.attach(record, file, fileKey);
    await outgoing.save();
    const info = fileInfo(record);
    this.deps.emit({ type: 'file_announced', file: info, targets: [...targets] });
    return outgoing;
  }

  /** Files left over from before a reload. */
  restore(records: readonly OutgoingTransfer[]): void {
    for (const record of records) {
      this.detached.set(record.file_id, record);
      this.deps.emit({ type: 'file_needs_source', file: fileInfo(record) });
    }
  }

  /**
   * The user picked a file again after a reload. `false` if it is not the same
   * one: encrypting other bytes with the old key is never allowed (crypto-spec §5).
   * Every chunk is checked again as it is read; the first one here already, so
   * a wrong pick is refused at once rather than failing on the way. The time is
   * not compared: Android browsers may hand over a copy made just now.
   */
  async reattach(fileId: FileId, file: File): Promise<boolean> {
    const record = this.detached.get(fileId);
    if (record?.size !== file.size || !(await sameStart(this.deps.db, record, file))) {
      return false;
    }
    const key = await storageKey(this.deps.db);
    const fileKey = await openFileKeyFromStorage(record.sealed_file_key, key, fileId);
    if (!fileKey.ok || !this.detached.delete(fileId)) {
      return false;
    }
    await this.revive(this.attach(record, file, fileKey.value));
    return true;
  }

  /** `false` if it is not a file of ours. */
  async cancel(fileId: FileId): Promise<boolean> {
    if (!(await this.stop(fileId))) {
      return false;
    }
    await this.sendCancel(fileId, 'user');
    return true;
  }

  /** Broadcasts without waiting for targets that have not answered. */
  startNow(fileId: FileId): void {
    this.files.get(fileId)?.startNow();
  }

  onAnnounceAck(ack: ControlBody<'FILE_ANNOUNCE_ACK'>): void {
    this.announcer.onAck(ack);
  }

  async onFeedback(from: number, message: Feedback): Promise<void> {
    const file = this.files.get(message.body.file_id);
    if (file === undefined) {
      return;
    }
    switch (message.type) {
      case 'FILE_ACCEPT':
        await file.engine.accept(from);
        return;
      case 'FILE_REJECT':
        file.engine.reject(from);
        return;
      case 'CHUNK_ACK':
        file.engine.chunkAck(from, message.body.ranges);
        return;
      case 'RESUME_REQUEST':
        file.engine.resumeRequest(from, message.body.missing);
        return;
      case 'FILE_VERIFIED':
        file.engine.verified(from, message.body.ok);
    }
  }

  /** A target stopped receiving (CANCEL). */
  onCancel(from: number, fileId: FileId, reason: string): void {
    const file = this.files.get(fileId);
    if (file?.record.targets.has(from) === true) {
      this.deps.emit({ type: 'file_cancelled', fileId, by: from, reason });
      file.engine.reject(from);
    }
  }

  /** ERROR naming one of our files: the relay stopped it (quota). */
  async onRelayError(fileId: FileId): Promise<boolean> {
    const known = await this.stop(fileId);
    if (known) {
      this.deps.emit({ type: 'file_failed', fileId, reason: 'quota' });
    }
    return known;
  }

  onPeerGone(peerId: number): void {
    for (const file of this.files.values()) {
      file.engine.targetGone(peerId);
    }
  }

  /** A target reconnected: it may have lost its MANIFEST. */
  async onPeerBack(peerId: number): Promise<void> {
    await this.sendManifest(peerId, [...this.files.values()]);
  }

  /** We reconnected: repeat what may have been lost with the old connection. */
  async onRejoined(): Promise<void> {
    this.announcer.onRejoined();
    const files = [...this.files.values()];
    for (const peerId of new Set(files.flatMap((f) => [...f.record.targets.keys()]))) {
      await this.sendManifest(peerId, files);
    }
    for (const file of files) {
      await file.engine.resume();
    }
  }

  async suspend(): Promise<void> {
    this.announcer.close();
    for (const file of this.files.values()) {
      await file.suspend();
    }
  }

  private attach(record: OutgoingTransfer, file: File, fileKey: CryptoKey): OutgoingFile {
    const { db, port, ownPeerId } = this.deps;
    const fileId = record.file_id;
    const outgoing = new OutgoingFile(record, file, fileKey, {
      db,
      port,
      ownPeerId,
      pairKeyOf: (peerId) => this.deps.pairKeyOf(peerId),
      emit: (event) => {
        this.deps.emit(event);
      },
      onReady: () => {
        this.queueLive(outgoing);
      },
      onSettled: (complete) => {
        this.files.delete(fileId);
        // Frees the sender slot the relay keeps until FILE_DONE or CANCEL.
        if (!complete) {
          void this.sendCancel(fileId, 'no_targets');
        }
      },
    });
    this.files.set(fileId, outgoing);
    return outgoing;
  }

  private async revive(file: OutgoingFile): Promise<void> {
    for (const peerId of file.record.targets.keys()) {
      await this.sendManifest(peerId, [file]);
    }
    await file.engine.resume();
  }

  /** Live broadcasts run one after another, in the order they became ready. */
  private queueLive(file: OutgoingFile): void {
    this.liveQueue = this.liveQueue.then(async () => {
      try {
        await file.engine.broadcast(file.signal);
        // Not awaited: resends must not hold up the next file.
        void file.engine
          .serveResends(file.signal)
          .catch((error: unknown) => this.onSendError(file, error));
      } catch (error) {
        await this.onSendError(file, error);
      }
    });
  }

  /**
   * The port fails only when the session ends: the file is kept for a reload.
   * Anything else means the `File` can no longer be read.
   */
  private async onSendError(file: OutgoingFile, error: unknown): Promise<void> {
    if (file.signal.aborted || error instanceof TransportClosedError) {
      return;
    }
    const fileId = file.record.file_id;
    await this.stop(fileId);
    this.deps.emit({ type: 'file_failed', fileId, reason: 'unreadable' });
    await this.sendCancel(fileId, 'unreadable');
  }

  /** Forgets a file for good; `false` if it is not ours. */
  private async stop(fileId: FileId): Promise<boolean> {
    const file = this.files.get(fileId);
    const detached = this.detached.delete(fileId);
    this.files.delete(fileId);
    if (file !== undefined) {
      await file.discard();
    } else if (detached) {
      await deleteTransfer(this.deps.db, this.deps.roomCode, fileId);
    }
    return file !== undefined || detached;
  }

  /** MANIFEST for the files `peerId` has not answered yet. */
  private async sendManifest(peerId: number, files: readonly OutgoingFile[]): Promise<void> {
    const pairKey = this.deps.pairKeyOf(peerId);
    const open = files
      .filter((f) => f.record.targets.get(peerId) === 'pending')
      .map((f) => manifestEntry(f.record));
    if (pairKey === undefined) {
      return;
    }
    const direction = { owner: this.deps.ownPeerId, target: peerId };
    for (let i = 0; i < open.length; i += MANIFEST_MAX_FILES) {
      const sealed = await sealFiles(pairKey, direction, open.slice(i, i + MANIFEST_MAX_FILES));
      await this.reliably(peerId, { type: 'MANIFEST', body: { sealed } });
    }
  }

  private sendCancel(fileId: FileId, reason: string): Promise<void> {
    return this.reliably(0, { type: 'CANCEL', body: { file_id: fileId, reason } });
  }

  /** Waits out a disconnect; once the session has ended there is nobody to tell. */
  private reliably(peerId: number, message: Message): Promise<void> {
    return this.deps.port.sendControl(frameFor(peerId, message)).catch(() => undefined);
  }
}

/** By content, or by name while no chunk was encrypted that could tell files apart. */
async function sameStart(db: IDBDatabase, record: OutgoingTransfer, file: File) {
  const hashes = new ChunkHashes(db, record.file_id);
  if (!(await hashes.knows(0))) {
    return record.name === safeFileName(file.name);
  }
  const first = await blobChunkSource(file, record.chunk_size).read(0);
  return hashes.check(0, first).then(
    () => true,
    (error: unknown) => {
      if (error instanceof SourceChangedError) {
        return false;
      }
      throw error;
    },
  );
}
