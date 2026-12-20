// Per-room session state, so a reload resumes without pairing again
// (crypto-spec §6: keys are stored as non-extractable CryptoKey objects).

import { generateStorageKey } from '../crypto';
import type { Limits } from '../protocol';
import { inTransaction, settle, STORES } from './idb';

export interface StoredPeer {
  pair_key: CryptoKey;
  device_name: string;
}

export interface SessionRecord {
  room_code: string;
  role: 'host' | 'member';
  peer_id: number;
  /** Replaced after every reconnect. */
  session_token: string;
  /** Host only: the relay asks for it on every join, reconnects included. */
  host_token?: string;
  /** Host only: whether the shared code lets people in. */
  shared_code?: boolean;
  /** Host: every approved member; member: the host (peer 1). */
  peers: Map<number, StoredPeer>;
  created_at: number;
  /** What the relay announced; absent in records of older app versions. */
  limits?: Limits;
}

export function saveSession(db: IDBDatabase, session: SessionRecord): Promise<void> {
  return inTransaction(db, STORES.sessions, 'readwrite', async (tx) => {
    await settle(tx.objectStore(STORES.sessions).put(session));
  });
}

export function loadSession(db: IDBDatabase, roomCode: string): Promise<SessionRecord | undefined> {
  return inTransaction(db, STORES.sessions, 'readonly', (tx) =>
    settle(tx.objectStore(STORES.sessions).get(roomCode) as IDBRequest<SessionRecord | undefined>),
  );
}

export function listSessions(db: IDBDatabase): Promise<SessionRecord[]> {
  return inTransaction(db, STORES.sessions, 'readonly', (tx) =>
    settle(tx.objectStore(STORES.sessions).getAll() as IDBRequest<SessionRecord[]>),
  );
}

const STORAGE_KEY = 'storage_key';

/** The device's storage key, created on first use. */
export async function storageKey(db: IDBDatabase): Promise<CryptoKey> {
  const existing = await inTransaction(db, STORES.settings, 'readonly', (tx) =>
    settle(tx.objectStore(STORES.settings).get(STORAGE_KEY) as IDBRequest<CryptoKey | undefined>),
  );
  if (existing !== undefined) {
    return existing;
  }
  const created = await generateStorageKey();
  // `add` fails if another tab won the race; then use the stored one.
  return inTransaction(db, STORES.settings, 'readwrite', async (tx) => {
    const store = tx.objectStore(STORES.settings);
    const current = (await settle(store.get(STORAGE_KEY))) as CryptoKey | undefined;
    if (current !== undefined) {
      return current;
    }
    await settle(store.add(created, STORAGE_KEY));
    return created;
  });
}
