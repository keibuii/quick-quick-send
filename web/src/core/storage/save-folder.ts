// The folder the user chose for received files. The browser keeps the access
// right itself and may ask again, so a stored handle is not yet permission.

import { inTransaction, settle, STORES } from './idb';

const KEY = 'save_folder';

export async function loadSaveFolder(db: IDBDatabase): Promise<FileSystemDirectoryHandle | null> {
  const folder = await inTransaction(db, STORES.settings, 'readonly', (tx) =>
    settle(
      tx.objectStore(STORES.settings).get(KEY) as IDBRequest<FileSystemDirectoryHandle | undefined>,
    ),
  );
  return folder ?? null;
}

export async function storeSaveFolder(
  db: IDBDatabase,
  folder: FileSystemDirectoryHandle | null,
): Promise<void> {
  await inTransaction(db, STORES.settings, 'readwrite', async (tx) => {
    const store = tx.objectStore(STORES.settings);
    await (folder === null ? settle(store.delete(KEY)) : settle(store.put(folder, KEY)));
  });
}
