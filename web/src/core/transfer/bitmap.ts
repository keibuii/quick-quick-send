// Which chunks of one file are present. Serializable for IndexedDB (resume).

import type { Bytes } from '../../lib/bytes';

/** Half-open `[start, end)`, as in CHUNK_ACK and RESUME_REQUEST. */
export type ChunkRange = [number, number];

export class ChunkBitmap {
  private readonly bits: Bytes;
  private present = 0;

  constructor(
    readonly totalChunks: number,
    bits?: Bytes,
  ) {
    this.bits = bits?.slice() ?? new Uint8Array(Math.ceil(totalChunks / 8));
    for (let i = 0; i < totalChunks; i += 1) {
      this.present += this.has(i) ? 1 : 0;
    }
  }

  has(index: number): boolean {
    return ((this.bits[index >>> 3] ?? 0) & (1 << (index & 7))) !== 0;
  }

  /** Returns `false` if the chunk was already present or is out of range. */
  set(index: number): boolean {
    if (index < 0 || index >= this.totalChunks || this.has(index)) {
      return false;
    }
    this.bits[index >>> 3] = (this.bits[index >>> 3] ?? 0) | (1 << (index & 7));
    this.present += 1;
    return true;
  }

  get count(): number {
    return this.present;
  }

  get complete(): boolean {
    return this.present === this.totalChunks;
  }

  /** The highest chunk present, or -1. */
  highest(): number {
    let index = this.totalChunks - 1;
    while (index >= 0 && !this.has(index)) {
      index -= 1;
    }
    return index;
  }

  /** Sorted, merged ranges of absent chunks. */
  missing(): ChunkRange[] {
    const ranges: ChunkRange[] = [];
    let start = -1;
    for (let i = 0; i <= this.totalChunks; i += 1) {
      const absent = i < this.totalChunks && !this.has(i);
      if (absent && start < 0) {
        start = i;
      } else if (!absent && start >= 0) {
        ranges.push([start, i]);
        start = -1;
      }
    }
    return ranges;
  }

  toBytes(): Bytes {
    return this.bits.slice();
  }
}

/** Sorted, merged ranges covering `indices` (any order, duplicates allowed). */
export function toRanges(indices: Iterable<number>): ChunkRange[] {
  const sorted = [...new Set(indices)].sort((a, b) => a - b);
  const ranges: ChunkRange[] = [];
  for (const index of sorted) {
    const last = ranges.at(-1);
    if (last?.[1] === index) {
      last[1] = index + 1;
    } else {
      ranges.push([index, index + 1]);
    }
  }
  return ranges;
}

/** Every index in `ranges`, clipped to `[0, limit)`. */
export function* rangeIndices(ranges: readonly ChunkRange[], limit: number): Generator<number> {
  for (const [start, end] of ranges) {
    for (let i = Math.max(0, start); i < Math.min(end, limit); i += 1) {
      yield i;
    }
  }
}
