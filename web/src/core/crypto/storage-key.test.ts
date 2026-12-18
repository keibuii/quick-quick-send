import { describe, expect, it } from 'vitest';

import { testFileId } from '../transfer/relay.fixture';
import { openChunk, sealChunk } from './chunk';
import { generateFileKey } from './file-key';
import { generateStorageKey, openFileKeyFromStorage, sealFileKeyForStorage } from './storage-key';

const FILE_ID = testFileId('0f0e0d0c0b0a09080706050403020100');

describe('storage key', () => {
  it('stores a file key that still works after reload', async () => {
    const [fileKey, storageKey] = await Promise.all([generateFileKey(), generateStorageKey()]);
    const sealed = await sealFileKeyForStorage(fileKey, storageKey, FILE_ID);
    const restored = await openFileKeyFromStorage(sealed, storageKey, FILE_ID);
    if (!restored.ok) {
      throw new Error(restored.error);
    }
    expect(restored.value.extractable).toBe(true);
    const position = { fileId: FILE_ID, chunkIndex: 0, totalChunks: 1 };
    const chunk = await sealChunk(fileKey, position, Uint8Array.of(1, 2, 3));
    expect((await openChunk(restored.value, chunk, 1)).ok).toBe(true);
  });

  it('binds the stored key to its file and its storage key', async () => {
    const [fileKey, storageKey] = await Promise.all([generateFileKey(), generateStorageKey()]);
    const sealed = await sealFileKeyForStorage(fileKey, storageKey, FILE_ID);
    const other = testFileId('00000000000000000000000000000001');
    expect((await openFileKeyFromStorage(sealed, storageKey, other)).ok).toBe(false);
    expect((await openFileKeyFromStorage(sealed, await generateStorageKey(), FILE_ID)).ok).toBe(
      false,
    );
  });
});
