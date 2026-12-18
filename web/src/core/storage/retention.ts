// Deletes what outlived its purpose (docs/design/06-web-client.md §5,
// crypto-spec §6): room keys after 24 h, unfinished transfers after 7 days.

import type { FileId } from '../protocol';
import { listSessions } from './sessions';
import { deleteRoom, deleteSession, deleteTransfer, listTransfers } from './transfers';
import { removeChunkFile, removeRoomFiles, type OpfsDirectory } from './opfs';

const HOUR_MS = 60 * 60 * 1000;
export const SESSION_TTL_MS = 24 * HOUR_MS;
export const TRANSFER_TTL_MS = 7 * 24 * HOUR_MS;

/** Runs at start-up; returns how many rooms and transfers were removed. */
export async function pruneExpired(db: IDBDatabase, root: OpfsDirectory, now = Date.now()) {
  let rooms = 0;
  for (const session of await listSessions(db)) {
    if (now - session.created_at > SESSION_TTL_MS) {
      await forgetRoom(db, root, session.room_code);
      rooms += 1;
    }
  }
  let transfers = 0;
  for (const record of await listTransfers(db)) {
    if (now - record.updated_at > TRANSFER_TTL_MS) {
      await forgetTransfer(db, root, record.room_code, record.file_id);
      transfers += 1;
    }
  }
  return { rooms, transfers };
}

/** The room is over: keys and unfinished files go, received files stay until saved. */
export async function closeRoom(db: IDBDatabase, root: OpfsDirectory, roomCode: string) {
  await deleteSession(db, roomCode);
  for (const record of await listTransfers(db, roomCode)) {
    if (record.direction === 'out' || record.state !== 'verified') {
      await forgetTransfer(db, root, roomCode, record.file_id);
    }
  }
}

/** Expired: keys, records and chunks go. */
export async function forgetRoom(db: IDBDatabase, root: OpfsDirectory, roomCode: string) {
  await deleteRoom(db, roomCode);
  await removeRoomFiles(root, roomCode);
}

/** File saved, rejected or failed its hash check. */
export async function forgetTransfer(
  db: IDBDatabase,
  root: OpfsDirectory,
  roomCode: string,
  fileId: FileId,
) {
  await deleteTransfer(db, roomCode, fileId);
  await removeChunkFile(root, roomCode, fileId);
}
