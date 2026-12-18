import type { Bytes } from './bytes';

const HEX_PAIR = /^(?:[0-9a-f]{2})*$/;

/** Lowercase hex, two characters per byte. */
export function toHex(bytes: Uint8Array): string {
  let out = '';
  for (const byte of bytes) {
    out += byte.toString(16).padStart(2, '0');
  }
  return out;
}

/** Parses lowercase hex; `null` for odd lengths, uppercase or other characters. */
export function fromHex(hex: string): Bytes | null {
  if (!HEX_PAIR.test(hex)) {
    return null;
  }
  const bytes = new Uint8Array(hex.length / 2);
  for (let i = 0; i < bytes.length; i += 1) {
    bytes[i] = Number.parseInt(hex.slice(2 * i, 2 * i + 2), 16);
  }
  return bytes;
}
