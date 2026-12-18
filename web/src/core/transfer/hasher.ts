// Streaming SHA-256 of a whole file (hash-wasm: Web Crypto has no streaming digest).

import { createSHA256 } from 'hash-wasm';

import type { Bytes } from '../../lib/bytes';

export interface Sha256Stream {
  /** Feed bytes in file order. */
  update(bytes: Uint8Array): void;
  digest(): Bytes;
}

export async function createSha256(): Promise<Sha256Stream> {
  const hasher = await createSHA256();
  hasher.init();
  return {
    update(bytes) {
      hasher.update(bytes);
    },
    digest() {
      return Uint8Array.from(hasher.digest('binary'));
    },
  };
}
