// SPAKE2 through WebAssembly (crates/qqs-crypto-wasm) and the PAKE_MSG
// payloads around it (crypto-spec §2-§3).

import type { Bytes } from '../../lib/bytes';
import { err, ok, type Result } from '../../lib/result';
import init, { Pake, type InitInput } from './wasm/qqs_crypto_wasm';

/** How a member joined, which also picks the PAKE password. */
export const PAKE_MODE = { pin: 0x01, roomSecret: 0x02, invite: 0x03 } as const;
export type PakeMode = (typeof PAKE_MODE)[keyof typeof PAKE_MODE];

/** A SPAKE2 message: side byte and compressed point. */
export const SPAKE2_MESSAGE_LEN = 33;
/** The host's commitment (ADR-0012). */
export const PAKE_COMMIT_LEN = 32;
const K_PAKE_LEN = 32;

let ready: Promise<unknown> | null = null;

/**
 * Loads the WASM module once. Browsers fetch it next to the bundle; tests
 * pass the bytes.
 */
export function loadPake(source?: InitInput): Promise<unknown> {
  ready ??= init(source === undefined ? undefined : { module_or_path: source });
  return ready;
}

export type PakeRole = 'host' | 'member';

/** One side of one SPAKE2 exchange; single use. */
export interface PakeExchange {
  /** The 33-byte SPAKE2 message. */
  readonly message: Bytes;
  /** `K_pake`. A wrong password is not detected here: KEY_CONFIRM fails later. */
  finish(peerMessage: Uint8Array): Result<Bytes, 'bad_message'>;
}

/** Call after `loadPake` has resolved. */
export function startPake(role: PakeRole, password: Uint8Array): PakeExchange {
  const pake = new Pake(role, password);
  const message = Uint8Array.from(pake.message);
  let finished = false;
  return {
    message,
    finish(peerMessage) {
      if (finished) {
        return err('bad_message');
      }
      finished = true;
      try {
        const key = Uint8Array.from(pake.finish(peerMessage));
        return key.length === K_PAKE_LEN ? ok(key) : err('bad_message');
      } catch {
        return err('bad_message');
      } finally {
        pake.free();
      }
    },
  };
}

/** The member's first PAKE_MSG, a pairing request: `mode` alone. */
export function pakeRequest(mode: PakeMode): Bytes {
  return Uint8Array.of(mode);
}

/** The mode of a pairing request; `null` for a bad length or unknown mode. */
export function parsePakeRequest(payload: Uint8Array): PakeMode | null {
  const mode = payload[0];
  return payload.length === 1 && isPakeMode(mode) ? mode : null;
}

function isPakeMode(value: number | undefined): value is PakeMode {
  return Object.values(PAKE_MODE).some((mode) => mode === value);
}
