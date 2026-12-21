import { IDBFactory } from 'fake-indexeddb';
import { describe, expect, it } from 'vitest';

import { utf8 } from '../../lib/bytes';
import { testFileId } from '../transfer/relay.fixture';
import { ChunkHashes, SourceChangedError } from './chunk-hashes';
import { openDatabase, STORES } from './idb';
import { deleteTransfer, saveTransfer, type OutgoingTransfer } from './transfers';

const FILE = testFileId('aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa');

function outgoing(): OutgoingTransfer {
  return {
    direction: 'out',
    room_code: '4821',
    file_id: FILE,
    name: 'a.png',
    mime: 'image/png',
    size: 3000,
    chunk_size: 1024,
    total_chunks: 3,
    last_modified: 0,
    sealed_file_key: new Uint8Array(60),
    targets: new Map(),
    live_sent: 0,
    updated_at: 0,
  };
}

function count(db: IDBDatabase): Promise<number> {
  return new Promise((resolve) => {
    const request = db.transaction(STORES.chunkHashes).objectStore(STORES.chunkHashes).count();
    request.onsuccess = () => {
      resolve(request.result);
    };
  });
}

describe('chunk hashes', () => {
  it('accept the same bytes again, also after a reload, and refuse others', async () => {
    const db = await openDatabase(new IDBFactory());
    await new ChunkHashes(db, FILE).check(1, utf8('chunk one'));
    const reloaded = new ChunkHashes(db, FILE);
    await reloaded.check(1, utf8('chunk one'));
    await expect(reloaded.check(1, utf8('chunk 1!!'))).rejects.toBeInstanceOf(SourceChangedError);
    await reloaded.check(2, utf8('never encrypted before'));
  });

  it('go with their transfer', async () => {
    const db = await openDatabase(new IDBFactory());
    await saveTransfer(db, outgoing());
    const hashes = new ChunkHashes(db, FILE);
    await hashes.check(0, utf8('a'));
    await hashes.check(2, utf8('c'));
    expect(await count(db)).toBe(2);
    await deleteTransfer(db, '4821', FILE);
    expect(await count(db)).toBe(0);
  });

  it('get their store when a database from before them is opened', async () => {
    const factory = new IDBFactory();
    const old = factory.open('qqs-old', 1);
    old.onupgradeneeded = () => {
      old.result.createObjectStore(STORES.settings);
    };
    await new Promise((resolve) => {
      old.onsuccess = resolve;
    });
    old.result.close();
    const db = await openDatabase(factory, 'qqs-old');
    expect([...db.objectStoreNames]).toContain(STORES.chunkHashes);
  });
});
