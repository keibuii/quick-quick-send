// What each chunk an owner encrypted hashed to. Chunk nonces are derived
// from (file_key, chunk_index), so a file picked again after a reload must
// give the very same bytes: encrypting other plaintext under the same nonce
// would leak both (docs/security/crypto-spec.md §5). Name, size and
// modification time alone do not prove that.

import { equalBytes, type Bytes } from '../../lib/bytes';
import type { FileId } from '../protocol';
import { inTransaction, settle, STORES } from './idb';

/** A chunk read now differs from the one encrypted before. */
export class SourceChangedError extends Error {
  constructor(readonly index: number) {
    super(`chunk ${String(index)} changed since it was encrypted`);
  }
}

export class ChunkHashes {
  private readonly known = new Map<number, Bytes>();

  constructor(
    private readonly db: IDBDatabase,
    private readonly fileId: FileId,
  ) {}

  /**
   * Resolves once `plaintext` may be encrypted as chunk `index`: its hash is
   * stored before the first time, and must match every time after.
   */
  async check(index: number, plaintext: Bytes): Promise<void> {
    const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', plaintext));
    const before = this.known.get(index) ?? (await this.load(index));
    if (before === undefined) {
      await this.store(index, digest);
    } else if (!equalBytes(before, digest)) {
      throw new SourceChangedError(index);
    }
    this.known.set(index, digest);
  }

  /** Whether chunk `index` was ever encrypted, so that `check` can tell files apart. */
  async knows(index: number): Promise<boolean> {
    return this.known.has(index) || (await this.load(index)) !== undefined;
  }

  private load(index: number): Promise<Bytes | undefined> {
    return inTransaction(this.db, STORES.chunkHashes, 'readonly', (tx) => {
      const request = tx.objectStore(STORES.chunkHashes).get([this.fileId, index]);
      return settle(request as IDBRequest<Bytes | undefined>);
    });
  }

  private store(index: number, digest: Bytes): Promise<void> {
    return inTransaction(this.db, STORES.chunkHashes, 'readwrite', async (tx) => {
      await settle(tx.objectStore(STORES.chunkHashes).put(digest, [this.fileId, index]));
    });
  }
}
