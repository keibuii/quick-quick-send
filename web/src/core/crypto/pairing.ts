// Key schedule after SPAKE2 (crypto-spec §3), with Web Crypto.

import { concatBytes, u32be, utf8, type Bytes } from '../../lib/bytes';

const LABELS = {
  pairKey: 'qqs/v1/pair-key',
  confirmHost: 'qqs/v1/confirm/host',
  confirmMember: 'qqs/v1/confirm/member',
  sas: 'qqs/v1/sas',
} as const;
const KEY_LEN = 32;
const SAS_SEED_LEN = 8;

/** Keys for one host–member pair. Only `sasSeed` is readable. */
export interface PairKeys {
  /** AES-256-GCM, non-extractable: MANIFEST and KEY_WRAP. */
  pairKey: CryptoKey;
  confirmHost: CryptoKey;
  confirmMember: CryptoKey;
  sasSeed: Bytes;
}

/**
 * `"qqs/v1|" ‖ room_code ‖ "|" ‖ u32_be(peer_id) ‖ "|" ‖ invite_id`;
 * `invite_id` is empty for the shared code.
 */
export function pairingContext(roomCode: string, peerId: number, inviteId: string): Bytes {
  const bar = utf8('|');
  return concatBytes(utf8('qqs/v1|'), utf8(roomCode), bar, u32be(peerId), bar, utf8(inviteId));
}

/** HKDF-SHA256 with `salt = context`, `IKM = K_pake`. */
export async function hkdf(kPake: Bytes, context: Bytes, info: string, length: number) {
  const ikm = await crypto.subtle.importKey('raw', kPake, 'HKDF', false, ['deriveBits']);
  const params = { name: 'HKDF', hash: 'SHA-256', salt: context, info: utf8(info) };
  return new Uint8Array(await crypto.subtle.deriveBits(params, ikm, 8 * length));
}

export async function derivePairKeys(kPake: Bytes, context: Bytes): Promise<PairKeys> {
  const bits = (info: string, length: number) => hkdf(kPake, context, info, length);
  const [pair, host, member, sasSeed] = await Promise.all([
    bits(LABELS.pairKey, KEY_LEN),
    bits(LABELS.confirmHost, KEY_LEN),
    bits(LABELS.confirmMember, KEY_LEN),
    bits(LABELS.sas, SAS_SEED_LEN),
  ]);
  return {
    pairKey: await importPairKey(pair),
    confirmHost: await importHmacKey(host),
    confirmMember: await importHmacKey(member),
    sasSeed,
  };
}

export function importPairKey(raw: Bytes): Promise<CryptoKey> {
  const usages: KeyUsage[] = ['encrypt', 'decrypt', 'wrapKey', 'unwrapKey'];
  return crypto.subtle.importKey('raw', raw, 'AES-GCM', false, usages);
}

function importHmacKey(raw: Bytes): Promise<CryptoKey> {
  const algorithm = { name: 'HMAC', hash: 'SHA-256' };
  return crypto.subtle.importKey('raw', raw, algorithm, false, ['sign', 'verify']);
}

/**
 * The host's PAKE_MSG before it sees the member's SPAKE2 message (ADR-0012):
 * `SHA-256("qqs/v1/pake-commit" ‖ context ‖ spake2_host)`.
 */
export async function pakeCommitment(context: Bytes, spake2Host: Bytes): Promise<Bytes> {
  const input = concatBytes(utf8('qqs/v1/pake-commit'), context, spake2Host);
  return new Uint8Array(await crypto.subtle.digest('SHA-256', input));
}

/** The four PAKE_MSG payloads, exactly as sent and in that order. */
export interface PakeMessages {
  mode: number;
  commit: Bytes;
  spake2Member: Bytes;
  spake2Host: Bytes;
}

/** `SHA-256(context ‖ mode ‖ commit ‖ spake2_member ‖ spake2_host)`. */
export async function transcript(context: Bytes, m: PakeMessages): Promise<Bytes> {
  const input = concatBytes(context, Uint8Array.of(m.mode), m.commit, m.spake2Member, m.spake2Host);
  return new Uint8Array(await crypto.subtle.digest('SHA-256', input));
}

/** KEY_CONFIRM payload: `HMAC(confirm_key, transcript)`. */
export async function keyConfirm(confirmKey: CryptoKey, transcriptHash: Bytes): Promise<Bytes> {
  return new Uint8Array(await crypto.subtle.sign('HMAC', confirmKey, transcriptHash));
}

/** Checks a received KEY_CONFIRM; Web Crypto compares in constant time. */
export function verifyKeyConfirm(confirmKey: CryptoKey, transcriptHash: Bytes, received: Bytes) {
  return crypto.subtle.verify('HMAC', confirmKey, received, transcriptHash);
}
