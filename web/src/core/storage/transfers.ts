// Per-file resume state (docs/design/04-transfer-and-resume.md, "Lưu trạng thái để resume").

import type { Bytes } from '../../lib/bytes';
import type { FileId } from '../protocol';
import type { TargetState } from '../transfer/sender';
import { inTransaction, settle, STORES } from './idb';

interface TransferBase {
  room_code: string;
  file_id: FileId;
  name: string;
  mime: string;
  last_modified: number;
  size: number;
  chunk_size: number;
  total_chunks: number;
  updated_at: number;
}

/** A file this device receives; chunks live in OPFS. */
export interface IncomingTransfer extends TransferBase {
  direction: 'in';
  owner_peer_id: number;
  /** Unwrapped from KEY_WRAP: non-extractable, decrypt only. `null` before KEY_WRAP. */
  file_key: CryptoKey | null;
  bitmap: Bytes;
  state: 'offered' | 'receiving' | 'verified' | 'failed';
  /** When the file was last handed to the device; absent if never. */
  saved_at?: number;
}

/** A file this device sends. The `File` itself is lost on reload: the user picks it again. */
export interface OutgoingTransfer extends TransferBase {
  direction: 'out';
  /** File key sealed with the storage key (`sealFileKeyForStorage`). */
  sealed_file_key: Bytes;
  targets: Map<number, TargetState>;
  /** Chunks broadcast so far, as of the last save. */
  live_sent: number;
}

export type TransferRecord = IncomingTransfer | OutgoingTransfer;

export function saveTransfer(db: IDBDatabase, record: TransferRecord): Promise<void> {
  return inTransaction(db, STORES.transfers, 'readwrite', async (tx) => {
    await settle(tx.objectStore(STORES.transfers).put(record));
  });
}

export function loadTransfer(
  db: IDBDatabase,
  roomCode: string,
  fileId: FileId,
): Promise<TransferRecord | undefined> {
  return inTransaction(db, STORES.transfers, 'readonly', (tx) => {
    const request = tx.objectStore(STORES.transfers).get([roomCode, fileId]);
    return settle(request as IDBRequest<TransferRecord | undefined>);
  });
}

export function listTransfers(db: IDBDatabase, roomCode?: string): Promise<TransferRecord[]> {
  return inTransaction(db, STORES.transfers, 'readonly', (tx) => {
    const store = tx.objectStore(STORES.transfers);
    const request =
      roomCode === undefined ? store.getAll() : store.index('room_code').getAll(roomCode);
    return settle(request as IDBRequest<TransferRecord[]>);
  });
}

/** Saves the receiver's bitmap; called at most about once a second while chunks arrive. */
export function saveBitmap(
  db: IDBDatabase,
  roomCode: string,
  fileId: FileId,
  bitmap: Bytes,
  now = Date.now(),
): Promise<void> {
  return inTransaction(db, STORES.transfers, 'readwrite', async (tx) => {
    const store = tx.objectStore(STORES.transfers);
    const record = (await settle(store.get([roomCode, fileId]))) as TransferRecord | undefined;
    if (record?.direction === 'in') {
      await settle(store.put({ ...record, bitmap, updated_at: now }));
    }
  });
}

/** Remembers that received files were handed to the device. */
export function markSaved(
  db: IDBDatabase,
  roomCode: string,
  fileIds: readonly FileId[],
  now = Date.now(),
): Promise<void> {
  return inTransaction(db, STORES.transfers, 'readwrite', async (tx) => {
    const store = tx.objectStore(STORES.transfers);
    for (const fileId of fileIds) {
      const record = (await settle(store.get([roomCode, fileId]))) as TransferRecord | undefined;
      if (record?.direction === 'in') {
        await settle(store.put({ ...record, saved_at: now }));
      }
    }
  });
}

export function deleteTransfer(db: IDBDatabase, roomCode: string, fileId: FileId): Promise<void> {
  return inTransaction(db, STORES.transfers, 'readwrite', async (tx) => {
    await settle(tx.objectStore(STORES.transfers).delete([roomCode, fileId]));
  });
}

/** Removes the room's `session_token`, `host_token` and pair keys. */
export function deleteSession(db: IDBDatabase, roomCode: string): Promise<void> {
  return inTransaction(db, STORES.sessions, 'readwrite', async (tx) => {
    await settle(tx.objectStore(STORES.sessions).delete(roomCode));
  });
}

/** Removes the room's session, keys and every transfer record. */
export function deleteRoom(db: IDBDatabase, roomCode: string): Promise<void> {
  return inTransaction(db, [STORES.sessions, STORES.transfers], 'readwrite', async (tx) => {
    await settle(tx.objectStore(STORES.sessions).delete(roomCode));
    const keys = await settle(
      tx.objectStore(STORES.transfers).index('room_code').getAllKeys(roomCode),
    );
    for (const key of keys) {
      await settle(tx.objectStore(STORES.transfers).delete(key));
    }
  });
}
