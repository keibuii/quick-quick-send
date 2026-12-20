// Received files that passed their check, waiting to be saved by the user.
// Independent of any room session: they outlive the room and a reload.

import type { FileId } from '../protocol';
import { chunkFileBlob, type OpfsDirectory } from './opfs';
import { forgetTransfer } from './retention';
import { listTransfers, loadTransfer, type IncomingTransfer } from './transfers';
import { zipFiles } from './zip';

export async function listReceived(db: IDBDatabase): Promise<IncomingTransfer[]> {
  const records = await listTransfers(db);
  return records.filter((r) => r.direction === 'in').filter((r) => r.state === 'verified');
}

/** The file's bytes, backed by disk, under its own name; `null` if not received. */
export async function openReceived(
  db: IDBDatabase,
  root: OpfsDirectory,
  roomCode: string,
  fileId: FileId,
): Promise<File | null> {
  const record = await loadTransfer(db, roomCode, fileId);
  if (record?.direction !== 'in' || record.state !== 'verified') {
    return null;
  }
  const blob = await chunkFileBlob(root, roomCode, fileId);
  return new File([blob], record.name, { type: record.mime, lastModified: record.last_modified });
}

/** Received files as one archive; `null` if one of them is missing. */
export async function zipReceived(
  db: IDBDatabase,
  root: OpfsDirectory,
  roomCode: string,
  fileIds: readonly FileId[],
): Promise<File | null> {
  const opened = await Promise.all(fileIds.map((id) => openReceived(db, root, roomCode, id)));
  const files = opened.filter((f) => f !== null);
  return files.length === fileIds.length
    ? new File([await zipFiles(files)], `QuickQuickSend-${roomCode}.zip`, {
        type: 'application/zip',
      })
    : null;
}

/** Deletes a received file; leaves files that are still arriving alone. */
export async function releaseReceived(
  db: IDBDatabase,
  root: OpfsDirectory,
  roomCode: string,
  fileId: FileId,
): Promise<void> {
  const record = await loadTransfer(db, roomCode, fileId);
  if (record?.direction === 'in' && record.state === 'verified') {
    await forgetTransfer(db, root, roomCode, fileId);
  }
}
