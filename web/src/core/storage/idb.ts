// A minimal promise layer over IndexedDB (docs/design/06-web-client.md §5).

const DB_NAME = 'qqs';
const DB_VERSION = 2;

export const STORES = {
  /** One record per room: session token and pair keys. */
  sessions: 'sessions',
  /** One record per file in a room, incoming or outgoing. */
  transfers: 'transfers',
  /** Device-wide values, such as the storage key. */
  settings: 'settings',
  /** SHA-256 of each chunk an owner has encrypted, keyed `[file_id, index]`. */
  chunkHashes: 'chunk_hashes',
} as const;

export type StoreName = (typeof STORES)[keyof typeof STORES];

export function openDatabase(
  factory: IDBFactory = indexedDB,
  name = DB_NAME,
): Promise<IDBDatabase> {
  const request = factory.open(name, DB_VERSION);
  request.onupgradeneeded = (event) => {
    const db = request.result;
    if (event.oldVersion < 1) {
      db.createObjectStore(STORES.sessions, { keyPath: 'room_code' });
      const transfers = db.createObjectStore(STORES.transfers, {
        keyPath: ['room_code', 'file_id'],
      });
      transfers.createIndex('room_code', 'room_code');
      db.createObjectStore(STORES.settings);
    }
    if (event.oldVersion < 2) {
      db.createObjectStore(STORES.chunkHashes);
    }
  };
  return settle(request);
}

export function settle<T>(request: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    request.onsuccess = () => {
      resolve(request.result);
    };
    request.onerror = () => {
      reject(request.error ?? new Error('IndexedDB request failed'));
    };
  });
}

/** Runs `work` in one transaction and resolves once it has committed. */
export function inTransaction<T>(
  db: IDBDatabase,
  stores: StoreName | StoreName[],
  mode: IDBTransactionMode,
  work: (tx: IDBTransaction) => Promise<T>,
): Promise<T> {
  const tx = db.transaction(stores, mode);
  const committed = new Promise<void>((resolve, reject) => {
    tx.oncomplete = () => {
      resolve();
    };
    tx.onabort = () => {
      reject(tx.error ?? new Error('IndexedDB transaction aborted'));
    };
  });
  return work(tx).then(async (result) => {
    await committed;
    return result;
  });
}
