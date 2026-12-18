// Binary payload layouts (docs/design/09-api-and-data-flow.md §5.2). Field
// names follow the wire, as in protocol/test-vectors.

import type { Bytes } from '../../lib/bytes';
import { fromHex, toHex } from '../../lib/hex';
import { err, ok, type Result } from '../../lib/result';
import { decodeError, type DecodeError } from './errors';

/** AES-GCM tag and nonce lengths. */
export const TAG_LEN = 16;
export const NONCE_LEN = 12;
const FILE_ID_LEN = 16;
const WRAPPED_KEY_LEN = 32;
const SHA256_LEN = 32;
const KEY_WRAP_SEALED_LEN = NONCE_LEN + WRAPPED_KEY_LEN + TAG_LEN;
const FILE_DONE_SEALED_LEN = SHA256_LEN + TAG_LEN;
const CHUNK_PREFIX_LEN = FILE_ID_LEN + 4;

/** 128-bit file id as 32 lowercase hex characters (its JSON form). */
export type FileId = string & { readonly brand: 'FileId' };

export function parseFileId(hex: string): FileId | null {
  return hex.length === 2 * FILE_ID_LEN && fromHex(hex) !== null ? (hex as FileId) : null;
}

/** `wrap_alg` byte of KEY_WRAP (crypto-spec §4); others are kept as-is. */
export const WRAP_ALG = { pairKey: 0x01, memberKey: 0x02 } as const;

/** DATA_CHUNK: `file_id(16) ‖ chunk_index(u32 BE) ‖ ciphertext ‖ tag(16)`. */
export interface DataChunk {
  file_id: FileId;
  chunk_index: number;
  /** `ciphertext ‖ tag`; a view into the frame, not a copy. */
  sealed: Bytes;
}

/** KEY_WRAP: `file_id(16) ‖ wrap_alg(1) ‖ nonce(12) ‖ wrapped_file_key(32) ‖ tag(16)`. */
export interface KeyWrap {
  file_id: FileId;
  wrap_alg: number;
  /** `nonce ‖ wrapped_file_key ‖ tag`; 60 bytes for known algorithms. */
  sealed: Bytes;
}

/** FILE_DONE: `file_id(16) ‖ encrypted_sha256(32) ‖ tag(16)`. */
export interface FileDone {
  file_id: FileId;
  sealed: Bytes;
}

const invalid = (what: string, reason: string): DecodeError =>
  decodeError('invalid_payload', `${what}: ${reason}`);

function readFileId(payload: Bytes): FileId {
  return toHex(payload.subarray(0, FILE_ID_LEN)) as FileId;
}

export function decodeDataChunk(payload: Bytes): Result<DataChunk, DecodeError> {
  if (payload.length < CHUNK_PREFIX_LEN + TAG_LEN) {
    return err(invalid('DATA_CHUNK', 'shorter than file_id + chunk_index + tag'));
  }
  const view = new DataView(payload.buffer, payload.byteOffset, CHUNK_PREFIX_LEN);
  return ok({
    file_id: readFileId(payload),
    chunk_index: view.getUint32(FILE_ID_LEN),
    sealed: payload.subarray(CHUNK_PREFIX_LEN),
  });
}

export function encodeDataChunk(chunk: DataChunk): Bytes {
  const out = withFileId(chunk.file_id, CHUNK_PREFIX_LEN + chunk.sealed.length);
  new DataView(out.buffer).setUint32(FILE_ID_LEN, chunk.chunk_index);
  out.set(chunk.sealed, CHUNK_PREFIX_LEN);
  return out;
}

export function decodeKeyWrap(payload: Bytes): Result<KeyWrap, DecodeError> {
  const alg = payload[FILE_ID_LEN];
  if (alg === undefined) {
    return err(invalid('KEY_WRAP', 'missing file_id or wrap_alg'));
  }
  const sealed = payload.subarray(FILE_ID_LEN + 1);
  const known = alg === WRAP_ALG.pairKey || alg === WRAP_ALG.memberKey;
  if (known && sealed.length !== KEY_WRAP_SEALED_LEN) {
    return err(invalid('KEY_WRAP', 'sealed key must be 60 bytes'));
  }
  return ok({ file_id: readFileId(payload), wrap_alg: alg, sealed });
}

export function encodeKeyWrap(wrap: KeyWrap): Bytes {
  const out = withFileId(wrap.file_id, FILE_ID_LEN + 1 + wrap.sealed.length);
  out[FILE_ID_LEN] = wrap.wrap_alg;
  out.set(wrap.sealed, FILE_ID_LEN + 1);
  return out;
}

export function decodeFileDone(payload: Bytes): Result<FileDone, DecodeError> {
  if (payload.length !== FILE_ID_LEN + FILE_DONE_SEALED_LEN) {
    return err(invalid('FILE_DONE', 'must be file_id + 48-byte sealed hash'));
  }
  return ok({ file_id: readFileId(payload), sealed: payload.subarray(FILE_ID_LEN) });
}

export function encodeFileDone(done: FileDone): Bytes {
  const out = withFileId(done.file_id, FILE_ID_LEN + done.sealed.length);
  out.set(done.sealed, FILE_ID_LEN);
  return out;
}

/** The 16 raw bytes of a file id (a `FileId` is always valid hex). */
export function fileIdBytes(fileId: FileId): Bytes {
  return fromHex(fileId) ?? new Uint8Array(FILE_ID_LEN);
}

/** A buffer of `length` bytes that starts with the raw file id. */
function withFileId(fileId: FileId, length: number): Bytes {
  const out = new Uint8Array(length);
  out.set(fileIdBytes(fileId));
  return out;
}
