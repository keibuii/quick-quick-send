// Per-file keys: KEY_WRAP and MANIFEST (crypto-spec §4). The pair key belongs
// to the owner–target pair; the AAD binds the direction O → T, so the relay
// cannot replay one direction's payload in the other.

import { concatBytes, u32be, utf8, type Bytes } from '../../lib/bytes';
import { err, ok, type Result } from '../../lib/result';
import { fileIdBytes, WRAP_ALG, type FileId, type KeyWrap } from '../protocol';
import { NONCE_LEN, open, seal, type OpenError } from './aead';
import { randomBytes } from './random';

/** Who sends (`owner`, the file's owner peer) and who receives (`target`). */
export interface Direction {
  owner: number;
  target: number;
}

/**
 * A fresh AES-256-GCM key for one file. Extractable, so it can be wrapped for
 * targets that accept late; it must never leave the transfer worker in clear.
 */
export function generateFileKey(): Promise<CryptoKey> {
  return crypto.subtle.generateKey({ name: 'AES-GCM', length: 256 }, true, ['encrypt', 'decrypt']);
}

function keyWrapAad(fileId: FileId, { owner, target }: Direction): Bytes {
  return concatBytes(utf8('qqs/v1/key-wrap'), fileIdBytes(fileId), u32be(owner), u32be(target));
}

/** KEY_WRAP body for one target (`wrap_alg = 0x01`, pair key). */
export async function wrapFileKey(
  fileKey: CryptoKey,
  pairKey: CryptoKey,
  fileId: FileId,
  direction: Direction,
  nonce: Bytes = randomBytes(NONCE_LEN),
): Promise<KeyWrap> {
  const params = { name: 'AES-GCM', iv: nonce, additionalData: keyWrapAad(fileId, direction) };
  const wrapped = new Uint8Array(await crypto.subtle.wrapKey('raw', fileKey, pairKey, params));
  return { file_id: fileId, wrap_alg: WRAP_ALG.pairKey, sealed: concatBytes(nonce, wrapped) };
}

export type UnwrapError = OpenError | 'unsupported_wrap_alg';

/** The target's copy of the file key: non-extractable, decrypt only. */
export async function unwrapFileKey(
  keyWrap: KeyWrap,
  pairKey: CryptoKey,
  direction: Direction,
): Promise<Result<CryptoKey, UnwrapError>> {
  if (keyWrap.wrap_alg !== WRAP_ALG.pairKey) {
    return err('unsupported_wrap_alg');
  }
  const nonce = keyWrap.sealed.slice(0, NONCE_LEN);
  const aad = keyWrapAad(keyWrap.file_id, direction);
  const params = { name: 'AES-GCM', iv: nonce, additionalData: aad };
  try {
    const wrapped = keyWrap.sealed.subarray(NONCE_LEN);
    const usages: KeyUsage[] = ['decrypt'];
    return ok(
      await crypto.subtle.unwrapKey('raw', wrapped, pairKey, params, 'AES-GCM', false, usages),
    );
  } catch {
    return err('auth_failed');
  }
}

function manifestAad({ owner, target }: Direction): Bytes {
  return concatBytes(utf8('qqs/v1/manifest'), u32be(owner), u32be(target));
}

/** MANIFEST payload: `nonce ‖ AES-GCM(pair_key, json)`. */
export async function sealManifest(
  pairKey: CryptoKey,
  direction: Direction,
  json: Bytes,
  nonce: Bytes = randomBytes(NONCE_LEN),
): Promise<Bytes> {
  return concatBytes(nonce, await seal(pairKey, nonce, json, manifestAad(direction)));
}

/** The manifest JSON bytes; validate them before use. */
export function openManifest(
  pairKey: CryptoKey,
  direction: Direction,
  payload: Bytes,
): Promise<Result<Bytes, OpenError>> {
  const nonce = payload.slice(0, NONCE_LEN);
  return open(pairKey, nonce, payload.subarray(NONCE_LEN), manifestAad(direction));
}
