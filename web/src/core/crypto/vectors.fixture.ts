// Loads protocol/test-vectors/crypto/*.json for the crypto tests.

import * as v from 'valibot';

import fileFile from '../../../../protocol/test-vectors/crypto/file.json';
import pairingFile from '../../../../protocol/test-vectors/crypto/pairing.json';
import type { Bytes } from '../../lib/bytes';
import { fromHex } from '../../lib/hex';
import { parseFileId, type FileId } from '../protocol';

export function hex(text: string): Bytes {
  const out = fromHex(text);
  if (out === null) {
    throw new Error('bad hex in crypto vectors');
  }
  return out;
}

export function fileId(text: string): FileId {
  const id = parseFileId(text);
  if (id === null) {
    throw new Error('bad file_id in crypto vectors');
  }
  return id;
}

const s = v.string();
const n = v.number();

const pairingSchema = v.object({
  sas_emoji: v.array(s),
  cases: v.array(
    v.object({
      name: s,
      mode: n,
      room_code: s,
      peer_id: n,
      invite_id: s,
      k_pake: s,
      pake_msg_host: s,
      pake_msg_member: s,
      expected: v.object({
        context: s,
        commit: s,
        pair_key: s,
        confirm_host: s,
        confirm_member: s,
        sas_seed: s,
        transcript: s,
        key_confirm_host: s,
        key_confirm_member: s,
        sas_indices: v.array(n),
        sas_emoji: v.array(s),
      }),
    }),
  ),
});

const direction = { name: s, owner: n, target: n, pair_key: s, nonce: s };

const fileSchema = v.object({
  key_wrap: v.array(
    v.object({ ...direction, file_key: s, file_id: s, expected: v.object({ aad: s, payload: s }) }),
  ),
  manifest: v.array(
    v.object({ ...direction, plaintext: s, expected: v.object({ aad: s, payload: s }) }),
  ),
  chunk: v.array(
    v.object({
      name: s,
      file_key: s,
      file_id: s,
      chunk_index: n,
      total_chunks: n,
      plaintext: s,
      expected: v.object({ nonce: s, aad: s, sealed: s }),
    }),
  ),
  file_done: v.array(
    v.object({
      name: s,
      file_key: s,
      file_id: s,
      sha256: s,
      expected: v.object({ nonce: s, aad: s, payload: s }),
    }),
  ),
});

export const pairingVectors = v.parse(pairingSchema, pairingFile);
export const fileVectors = v.parse(fileSchema, fileFile);

/** An AES-GCM key from vector bytes; extractable so it can also be wrapped. */
export function aesKey(raw: string): Promise<CryptoKey> {
  const usages: KeyUsage[] = ['encrypt', 'decrypt', 'wrapKey', 'unwrapKey'];
  return crypto.subtle.importKey('raw', hex(raw), 'AES-GCM', true, usages);
}
