// Splitting a file into fixed-size chunks (docs/design/04-transfer-and-resume.md).

import type { Bytes } from '../../lib/bytes';

/** `ceil(size / chunk_size)`; an empty file has no chunks. */
export function chunkCount(size: number, chunkSize: number): number {
  return Math.ceil(size / chunkSize);
}

/** Byte length of chunk `index`; only the last chunk may be shorter. */
export function chunkLength(index: number, size: number, chunkSize: number): number {
  return Math.max(0, Math.min(chunkSize, size - index * chunkSize));
}

/** Reads plaintext chunks on demand, so memory stays at a few chunks. */
export interface ChunkSource {
  read(index: number): Promise<Bytes>;
}

export function blobChunkSource(blob: Blob, chunkSize: number): ChunkSource {
  return {
    async read(index) {
      const start = index * chunkSize;
      return new Uint8Array(await blob.slice(start, start + chunkSize).arrayBuffer());
    },
  };
}
