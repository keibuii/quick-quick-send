// AES-256-GCM with a 96-bit nonce and a 128-bit tag (crypto-spec §1).

import type { Bytes } from '../../lib/bytes';
import { err, ok, type Result } from '../../lib/result';

export const NONCE_LEN = 12;

/** Decryption failed: wrong key, wrong context (AAD) or tampered data. */
export type OpenError = 'auth_failed';

export async function seal(key: CryptoKey, nonce: Bytes, plaintext: Bytes, aad: Bytes) {
  const params = { name: 'AES-GCM', iv: nonce, additionalData: aad };
  return new Uint8Array(await crypto.subtle.encrypt(params, key, plaintext));
}

export async function open(
  key: CryptoKey,
  nonce: Bytes,
  sealed: Bytes,
  aad: Bytes,
): Promise<Result<Bytes, OpenError>> {
  try {
    const params = { name: 'AES-GCM', iv: nonce, additionalData: aad };
    return ok(new Uint8Array(await crypto.subtle.decrypt(params, key, sealed)));
  } catch {
    return err('auth_failed');
  }
}
