// The owner's file keys at rest (crypto-spec §4 and §6): wrapped with a
// non-extractable storage key, never written in clear.

import { concatBytes, utf8, type Bytes } from '../../lib/bytes';
import { err, ok, type Result } from '../../lib/result';
import { fileIdBytes, type FileId } from '../protocol';
import { NONCE_LEN, type OpenError } from './aead';
import { randomBytes } from './random';

/** Generated on first use and kept in IndexedDB; script can never read its bytes. */
export function generateStorageKey(): Promise<CryptoKey> {
  const algorithm = { name: 'AES-GCM', length: 256 };
  return crypto.subtle.generateKey(algorithm, false, ['wrapKey', 'unwrapKey']);
}

function storedKeyParams(fileId: FileId, nonce: Bytes): AesGcmParams {
  const additionalData = concatBytes(utf8('qqs/v1/stored-file-key'), fileIdBytes(fileId));
  return { name: 'AES-GCM', iv: nonce, additionalData };
}

/** `nonce ‖ AES-GCM(storage_key, file_key)`, to store with the outgoing transfer. */
export async function sealFileKeyForStorage(
  fileKey: CryptoKey,
  storageKey: CryptoKey,
  fileId: FileId,
): Promise<Bytes> {
  const nonce = randomBytes(NONCE_LEN);
  const params = storedKeyParams(fileId, nonce);
  return concatBytes(
    nonce,
    new Uint8Array(await crypto.subtle.wrapKey('raw', fileKey, storageKey, params)),
  );
}

/** The owner's file key again: extractable, so targets that accept late can still get it. */
export async function openFileKeyFromStorage(
  sealed: Bytes,
  storageKey: CryptoKey,
  fileId: FileId,
): Promise<Result<CryptoKey, OpenError>> {
  const params = storedKeyParams(fileId, sealed.slice(0, NONCE_LEN));
  const usages: KeyUsage[] = ['encrypt', 'decrypt'];
  try {
    const wrapped = sealed.subarray(NONCE_LEN);
    return ok(
      await crypto.subtle.unwrapKey('raw', wrapped, storageKey, params, 'AES-GCM', true, usages),
    );
  } catch {
    return err('auth_failed');
  }
}
