// DATA_CHUNK and FILE_DONE encryption under the file key (crypto-spec §5).

import { concatBytes, u32be, utf8, type Bytes } from '../../lib/bytes';
import type { Result } from '../../lib/result';
import {
  fileIdBytes,
  MSG_TYPES,
  PROTOCOL_VERSION,
  type DataChunk,
  type FileDone,
  type FileId,
} from '../protocol';
import { NONCE_LEN, open, seal, type OpenError } from './aead';

/** Reserved for FILE_DONE; chunk nonces start with four zero bytes, so they never collide. */
const FILE_DONE_NONCE = concatBytes(Uint8Array.of(0xff, 0xff, 0xff, 0xff), new Uint8Array(8));

export interface ChunkPosition {
  fileId: FileId;
  chunkIndex: number;
  totalChunks: number;
}

/**
 * `0x00000000 ‖ u64_be(chunk_index)`. Deterministic, so a resent chunk is
 * byte-identical; safe because each file key encrypts one file only.
 */
export function chunkNonce(chunkIndex: number): Bytes {
  const nonce = new Uint8Array(NONCE_LEN);
  new DataView(nonce.buffer).setBigUint64(4, BigInt(chunkIndex));
  return nonce;
}

/** `version ‖ msg_type ‖ file_id ‖ u32_be(chunk_index) ‖ u32_be(total_chunks)`. */
export function chunkAad({ fileId, chunkIndex, totalChunks }: ChunkPosition): Bytes {
  const header = Uint8Array.of(PROTOCOL_VERSION, MSG_TYPES.DATA_CHUNK.code);
  return concatBytes(header, fileIdBytes(fileId), u32be(chunkIndex), u32be(totalChunks));
}

/**
 * DATA_CHUNK body. Never encrypt two different plaintexts at one position
 * with one key: if the file may have changed, generate a new file key.
 */
export async function sealChunk(
  fileKey: CryptoKey,
  position: ChunkPosition,
  plaintext: Bytes,
): Promise<DataChunk> {
  const nonce = chunkNonce(position.chunkIndex);
  const sealed = await seal(fileKey, nonce, plaintext, chunkAad(position));
  return { file_id: position.fileId, chunk_index: position.chunkIndex, sealed };
}

export function openChunk(
  fileKey: CryptoKey,
  chunk: DataChunk,
  totalChunks: number,
): Promise<Result<Bytes, OpenError>> {
  const position = { fileId: chunk.file_id, chunkIndex: chunk.chunk_index, totalChunks };
  return open(fileKey, chunkNonce(chunk.chunk_index), chunk.sealed, chunkAad(position));
}

function fileDoneAad(fileId: FileId): Bytes {
  return concatBytes(utf8('qqs/v1/file-done'), fileIdBytes(fileId));
}

/** FILE_DONE body: the whole file's SHA-256, sealed. */
export async function sealFileDone(
  fileKey: CryptoKey,
  fileId: FileId,
  sha256: Bytes,
): Promise<FileDone> {
  return {
    file_id: fileId,
    sealed: await seal(fileKey, FILE_DONE_NONCE, sha256, fileDoneAad(fileId)),
  };
}

/** The sender's SHA-256 of the whole file. */
export function openFileDone(
  fileKey: CryptoKey,
  done: FileDone,
): Promise<Result<Bytes, OpenError>> {
  return open(fileKey, FILE_DONE_NONCE, done.sealed, fileDoneAad(done.file_id));
}
