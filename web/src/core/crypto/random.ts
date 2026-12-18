// Pairing secrets (crypto-spec §2). Never send them to the relay or log them.

import type { Bytes } from '../../lib/bytes';

const PIN_DIGITS = 6;
const PIN_RANGE = 10 ** PIN_DIGITS;
const SECRET_LEN = 16;
const INVITE_ID_LEN = 6;

export function randomBytes(length: number): Bytes {
  return crypto.getRandomValues(new Uint8Array(length));
}

/**
 * Six uniform digits. Rejection sampling: `% 10^6` on a u32 would make low
 * values slightly more likely.
 */
export function generatePin(): string {
  const limit = Math.floor(2 ** 32 / PIN_RANGE) * PIN_RANGE;
  const word = new Uint32Array(1);
  for (;;) {
    crypto.getRandomValues(word);
    const value = word[0] ?? limit;
    if (value < limit) {
      return String(value % PIN_RANGE).padStart(PIN_DIGITS, '0');
    }
  }
}

/** `room_secret` / `invite_secret`: 16 random bytes, carried in the URL fragment. */
export function generateSecret(): Bytes {
  return randomBytes(SECRET_LEN);
}

/** `invite_id = base64url(random(6))`; the relay knows it, not the secret. */
export function generateInviteId(): string {
  return toBase64Url(randomBytes(INVITE_ID_LEN));
}

/** A secret from a link; `null` if it is not one. */
export function parseSecret(text: string): Bytes | null {
  if (!/^[\w-]{22}$/.test(text)) {
    return null;
  }
  const binary = atob(text.replaceAll('-', '+').replaceAll('_', '/'));
  return Uint8Array.from(binary, (c) => c.charCodeAt(0));
}

export function toBase64Url(bytes: Uint8Array): string {
  const binary = String.fromCharCode(...bytes);
  return btoa(binary).replaceAll('+', '-').replaceAll('/', '_').replace(/=+$/, '');
}
