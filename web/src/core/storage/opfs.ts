// Received chunks in the origin private file system, written at their offset
// through a synchronous access handle (worker only): `/{room}/{file_id}.part`.

import type { Bytes } from '../../lib/bytes';
import type { FileId } from '../protocol';
import type { ChunkStore } from '../transfer/ports';

/** The parts of the OPFS API used here (worker-only types are not in the DOM lib). */
export interface SyncAccessHandle {
  read(buffer: Uint8Array, options: { at: number }): number;
  write(buffer: Uint8Array, options: { at: number }): number;
  truncate(size: number): void;
  getSize(): number;
  flush(): void;
  close(): void;
}

export interface OpfsFileHandle {
  createSyncAccessHandle(): Promise<SyncAccessHandle>;
  getFile(): Promise<File>;
}

export interface OpfsDirectory {
  getDirectoryHandle(name: string, options?: { create?: boolean }): Promise<OpfsDirectory>;
  getFileHandle(name: string, options?: { create?: boolean }): Promise<OpfsFileHandle>;
  removeEntry(name: string, options?: { recursive?: boolean }): Promise<void>;
}

export function opfsRoot(): Promise<OpfsDirectory> {
  // The real handles have these members in workers, where this runs.
  return navigator.storage.getDirectory() as Promise<unknown> as Promise<OpfsDirectory>;
}

const partName = (fileId: FileId) => `${fileId}.part`;

export interface ChunkFile extends ChunkStore {
  /** Before the bitmap is saved, so it never claims chunks that are not on disk. */
  flush(): void;
  /** Releases the lock; required before the file can be read as a `File`. */
  close(): void;
}

/** Opens (or creates) a file's chunk store, sized to the whole file. */
export async function openChunkFile(
  root: OpfsDirectory,
  roomCode: string,
  fileId: FileId,
  size: number,
): Promise<ChunkFile> {
  const room = await root.getDirectoryHandle(roomCode, { create: true });
  const file = await room.getFileHandle(partName(fileId), { create: true });
  const handle = await file.createSyncAccessHandle();
  if (handle.getSize() !== size) {
    handle.truncate(size);
  }
  return {
    write(offset, data) {
      if (handle.write(data, { at: offset }) !== data.length) {
        return Promise.reject(new Error('short OPFS write'));
      }
      return Promise.resolve();
    },
    read(offset, length): Promise<Bytes> {
      const buffer = new Uint8Array(length);
      const read = handle.read(buffer, { at: offset });
      return Promise.resolve(buffer.subarray(0, read));
    },
    flush() {
      handle.flush();
    },
    close() {
      handle.flush();
      handle.close();
    },
  };
}

/** The finished file, for saving or sharing (close the chunk file first). */
export async function chunkFileBlob(root: OpfsDirectory, roomCode: string, fileId: FileId) {
  const room = await root.getDirectoryHandle(roomCode);
  return (await room.getFileHandle(partName(fileId))).getFile();
}

export async function removeChunkFile(root: OpfsDirectory, roomCode: string, fileId: FileId) {
  const room = await root.getDirectoryHandle(roomCode, { create: true });
  await room.removeEntry(partName(fileId)).catch(() => undefined);
}

export async function removeRoomFiles(root: OpfsDirectory, roomCode: string): Promise<void> {
  await root.removeEntry(roomCode, { recursive: true }).catch(() => undefined);
}

/** Bytes still free for this origin, to check before FILE_ACCEPT; `null` if unknown. */
export async function freeBytes(
  storage: StorageManager = navigator.storage,
): Promise<number | null> {
  const { quota, usage } = await storage.estimate();
  return quota === undefined || usage === undefined ? null : Math.max(0, quota - usage);
}
