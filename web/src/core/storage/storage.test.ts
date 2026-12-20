import { IDBFactory } from 'fake-indexeddb';
import { beforeEach, describe, expect, it } from 'vitest';

import {
  generateFileKey,
  importPairKey,
  openFileKeyFromStorage,
  sealFileKeyForStorage,
} from '../crypto';
import { testFileId } from '../transfer/relay.fixture';
import { openDatabase } from './idb';
import { chunkFileBlob, openChunkFile, removeChunkFile } from './opfs';
import { MemoryDirectory } from './opfs.fixture';
import { pruneExpired, SAVED_TTL_MS, SESSION_TTL_MS, TRANSFER_TTL_MS } from './retention';
import { loadSession, saveSession, storageKey, type SessionRecord } from './sessions';
import {
  listTransfers,
  loadTransfer,
  saveBitmap,
  saveTransfer,
  type IncomingTransfer,
} from './transfers';

const FILE_A = testFileId('aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa');
const FILE_B = testFileId('bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb');
const NOW = 1_800_000_000_000;

let db: IDBDatabase;

beforeEach(async () => {
  db = await openDatabase(new IDBFactory());
});

async function session(roomCode: string, createdAt = NOW): Promise<SessionRecord> {
  const pairKey = await importPairKey(crypto.getRandomValues(new Uint8Array(32)));
  return {
    room_code: roomCode,
    role: 'member',
    peer_id: 2,
    session_token: 'token',
    peers: new Map([[1, { pair_key: pairKey, device_name: 'Host' }]]),
    created_at: createdAt,
  };
}

function incoming(roomCode: string, fileId = FILE_A, updatedAt = NOW): IncomingTransfer {
  return {
    direction: 'in',
    room_code: roomCode,
    file_id: fileId,
    name: 'IMG_0001.HEIC',
    mime: 'image/heic',
    size: 3000,
    chunk_size: 1024,
    total_chunks: 3,
    last_modified: NOW,
    owner_peer_id: 1,
    file_key: null,
    bitmap: new Uint8Array(1),
    state: 'receiving',
    updated_at: updatedAt,
  };
}

describe('sessions', () => {
  it('keep pair keys usable but unreadable across a reload', async () => {
    await saveSession(db, await session('4821'));
    const loaded = await loadSession(db, '4821');
    const key = loaded?.peers.get(1)?.pair_key;
    expect(key?.extractable).toBe(false);
    expect(key?.usages).toContain('wrapKey');
    expect(await loadSession(db, 'nope')).toBeUndefined();
  });

  it('create the storage key once', async () => {
    const first = await storageKey(db);
    expect(first.extractable).toBe(false);
    // IndexedDB returns a fresh clone each time: check it is the same key by using it.
    const fileKey = await generateFileKey();
    const sealed = await sealFileKeyForStorage(fileKey, first, FILE_A);
    expect((await openFileKeyFromStorage(sealed, await storageKey(db), FILE_A)).ok).toBe(true);
  });
});

describe('transfers', () => {
  it('store records per room and update the bitmap', async () => {
    const record = { ...incoming('4821'), file_key: await generateFileKey() };
    await saveTransfer(db, record);
    await saveTransfer(db, incoming('4821', FILE_B));
    await saveTransfer(db, incoming('9999'));
    expect(await listTransfers(db, '4821')).toHaveLength(2);

    await saveBitmap(db, '4821', FILE_A, Uint8Array.of(0b101), NOW + 5);
    const loaded = await loadTransfer(db, '4821', FILE_A);
    expect(loaded?.direction === 'in' && loaded.bitmap).toEqual(Uint8Array.of(0b101));
    expect(loaded?.updated_at).toBe(NOW + 5);
  });
});

describe('OPFS chunk files', () => {
  it('write chunks at their offset, in any order', async () => {
    const root = new MemoryDirectory();
    const file = await openChunkFile(root, '4821', FILE_A, 10);
    await file.write(6, Uint8Array.of(7, 8, 9, 10));
    await file.write(0, Uint8Array.of(1, 2, 3, 4, 5, 6));
    expect(await file.read(4, 4)).toEqual(Uint8Array.of(5, 6, 7, 8));
    file.close();

    const blob = await chunkFileBlob(root, '4821', FILE_A);
    expect(new Uint8Array(await blob.arrayBuffer())).toEqual(
      Uint8Array.from({ length: 10 }, (_, i) => i + 1),
    );

    // Reopening for resume keeps what was written.
    const again = await openChunkFile(root, '4821', FILE_A, 10);
    expect(await again.read(0, 2)).toEqual(Uint8Array.of(1, 2));
    again.close();
    await removeChunkFile(root, '4821', FILE_A);
    await expect(chunkFileBlob(root, '4821', FILE_A)).rejects.toThrow();
  });
});

describe('retention', () => {
  it('drops old rooms and stale transfers with their chunks', async () => {
    const root = new MemoryDirectory();
    await saveSession(db, await session('old', NOW - SESSION_TTL_MS - 1));
    await saveSession(db, await session('new'));
    await saveTransfer(db, incoming('old'));
    await saveTransfer(db, incoming('new', FILE_A, NOW - TRANSFER_TTL_MS - 1));
    await saveTransfer(db, incoming('new', FILE_B));
    (await openChunkFile(root, 'old', FILE_A, 1)).close();
    (await openChunkFile(root, 'new', FILE_A, 1)).close();

    expect(await pruneExpired(db, root, NOW)).toEqual({ rooms: 1, transfers: 1 });
    expect(await loadSession(db, 'old')).toBeUndefined();
    expect((await listTransfers(db)).map((t) => [t.room_code, t.file_id])).toEqual([
      ['new', FILE_B],
    ]);
    await expect(chunkFileBlob(root, 'old', FILE_A)).rejects.toThrow();
    await expect(chunkFileBlob(root, 'new', FILE_A)).rejects.toThrow();
  });

  it('keeps received files for a week, also when their room has expired', async () => {
    const root = new MemoryDirectory();
    const receivedAt = NOW - SESSION_TTL_MS - 1;
    await saveSession(db, await session('old', receivedAt));
    await saveTransfer(db, { ...incoming('old', FILE_A, receivedAt), state: 'verified' });
    (await openChunkFile(root, 'old', FILE_A, 1)).close();

    expect(await pruneExpired(db, root, NOW)).toEqual({ rooms: 1, transfers: 0 });
    expect((await chunkFileBlob(root, 'old', FILE_A)).size).toBe(1);

    const later = receivedAt + TRANSFER_TTL_MS + 1;
    expect(await pruneExpired(db, root, later)).toEqual({ rooms: 0, transfers: 1 });
    await expect(chunkFileBlob(root, 'old', FILE_A)).rejects.toThrow();
  });

  it('keeps a saved file only for a day after it was last saved', async () => {
    const root = new MemoryDirectory();
    const saved = { ...incoming('old', FILE_A, NOW - TRANSFER_TTL_MS), state: 'verified' } as const;
    await saveTransfer(db, { ...saved, saved_at: NOW });

    expect(await pruneExpired(db, root, NOW + SAVED_TTL_MS)).toEqual({ rooms: 0, transfers: 0 });
    expect(await pruneExpired(db, root, NOW + SAVED_TTL_MS + 1)).toEqual({
      rooms: 0,
      transfers: 1,
    });
  });
});
