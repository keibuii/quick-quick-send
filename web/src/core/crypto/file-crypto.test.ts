import { describe, expect, it } from 'vitest';

import { toHex } from '../../lib/hex';
import { encodeMessage, type DataChunk } from '../protocol';
import { chunkAad, chunkNonce, openChunk, openFileDone, sealChunk, sealFileDone } from './chunk';
import { openManifest, sealManifest, unwrapFileKey, wrapFileKey } from './file-key';
import { aesKey, fileId, fileVectors, hex } from './vectors.fixture';

describe('KEY_WRAP', () => {
  it.each(fileVectors.key_wrap)('$name', async (vector) => {
    const pairKey = await aesKey(vector.pair_key);
    const direction = { owner: vector.owner, target: vector.target };
    const id = fileId(vector.file_id);
    const wrap = await wrapFileKey(
      await aesKey(vector.file_key),
      pairKey,
      id,
      direction,
      hex(vector.nonce),
    );
    expect(toHex(encodeMessage(0, { type: 'KEY_WRAP', body: wrap }).payload)).toBe(
      vector.expected.payload,
    );

    const unwrapped = await unwrapFileKey(wrap, pairKey, direction);
    if (!unwrapped.ok) {
      throw new Error(unwrapped.error);
    }
    // The unwrapped key decrypts what the original key sealed.
    const position = { fileId: id, chunkIndex: 0, totalChunks: 1 };
    const chunk = await sealChunk(await aesKey(vector.file_key), position, hex('abcd'));
    const opened = await openChunk(unwrapped.value, chunk, 1);
    expect(opened.ok && toHex(opened.value)).toBe('abcd');

    const reversed = { owner: vector.target, target: vector.owner };
    expect(await unwrapFileKey(wrap, pairKey, reversed)).toEqual({
      ok: false,
      error: 'auth_failed',
    });
    expect(await unwrapFileKey({ ...wrap, wrap_alg: 0x02 }, pairKey, direction)).toEqual({
      ok: false,
      error: 'unsupported_wrap_alg',
    });
  });
});

describe('MANIFEST', () => {
  it.each(fileVectors.manifest)('$name', async (vector) => {
    const pairKey = await aesKey(vector.pair_key);
    const direction = { owner: vector.owner, target: vector.target };
    const payload = await sealManifest(
      pairKey,
      direction,
      hex(vector.plaintext),
      hex(vector.nonce),
    );
    expect(toHex(payload)).toBe(vector.expected.payload);

    const opened = await openManifest(pairKey, direction, payload);
    expect(opened.ok && toHex(opened.value)).toBe(vector.plaintext);
    const replayed = await openManifest(pairKey, { owner: 99, target: vector.target }, payload);
    expect(replayed.ok).toBe(false);
  });
});

describe('DATA_CHUNK', () => {
  it.each(fileVectors.chunk)('$name', async (vector) => {
    const fileKey = await aesKey(vector.file_key);
    const position = {
      fileId: fileId(vector.file_id),
      chunkIndex: vector.chunk_index,
      totalChunks: vector.total_chunks,
    };
    expect(toHex(chunkNonce(vector.chunk_index))).toBe(vector.expected.nonce);
    expect(toHex(chunkAad(position))).toBe(vector.expected.aad);

    const chunk = await sealChunk(fileKey, position, hex(vector.plaintext));
    expect(toHex(chunk.sealed)).toBe(vector.expected.sealed);
    const opened = await openChunk(fileKey, chunk, vector.total_chunks);
    expect(opened.ok && toHex(opened.value)).toBe(vector.plaintext);

    // A chunk moved to another index or file length fails authentication.
    const moved: DataChunk = { ...chunk, chunk_index: vector.chunk_index + 1 };
    expect((await openChunk(fileKey, moved, vector.total_chunks)).ok).toBe(false);
    expect((await openChunk(fileKey, chunk, vector.total_chunks + 1)).ok).toBe(false);
  });
});

describe('FILE_DONE', () => {
  it.each(fileVectors.file_done)('$name', async (vector) => {
    const fileKey = await aesKey(vector.file_key);
    const done = await sealFileDone(fileKey, fileId(vector.file_id), hex(vector.sha256));
    expect(toHex(encodeMessage(0, { type: 'FILE_DONE', body: done }).payload)).toBe(
      vector.expected.payload,
    );

    const opened = await openFileDone(fileKey, done);
    expect(opened.ok && toHex(opened.value)).toBe(vector.sha256);
    const tampered = done.sealed.slice();
    tampered[0] = (tampered[0] ?? 0) ^ 1;
    expect((await openFileDone(fileKey, { ...done, sealed: tampered })).ok).toBe(false);
  });
});
