import { describe, expect, it } from 'vitest';

import { ChunkBitmap, rangeIndices, toRanges } from './bitmap';
import { ResendQueue } from './resend-queue';

describe('ChunkBitmap', () => {
  it('tracks chunks and lists the missing ranges', () => {
    const bitmap = new ChunkBitmap(10);
    expect(bitmap.missing()).toEqual([[0, 10]]);
    for (const i of [0, 1, 4, 9]) {
      expect(bitmap.set(i)).toBe(true);
    }
    expect(bitmap.set(4)).toBe(false);
    expect(bitmap.set(10)).toBe(false);
    expect(bitmap.count).toBe(4);
    expect(bitmap.missing()).toEqual([
      [2, 4],
      [5, 9],
    ]);
  });

  it('restores from its bytes', () => {
    const bitmap = new ChunkBitmap(20);
    bitmap.set(3);
    bitmap.set(17);
    const restored = new ChunkBitmap(20, bitmap.toBytes());
    expect(restored.count).toBe(2);
    expect(restored.has(17)).toBe(true);
  });

  it('is complete for an empty file', () => {
    expect(new ChunkBitmap(0).complete).toBe(true);
  });
});

describe('ranges', () => {
  it('merge indices into sorted half-open ranges', () => {
    expect(toRanges([5, 1, 2, 3, 3, 9])).toEqual([
      [1, 4],
      [5, 6],
      [9, 10],
    ]);
    expect([
      ...rangeIndices(
        [
          [2, 4],
          [8, 12],
        ],
        10,
      ),
    ]).toEqual([2, 3, 8, 9]);
  });
});

describe('ResendQueue', () => {
  it('serves targets in turn, lowest index first', () => {
    const queue = new ResendQueue(100);
    queue.add(2, [[0, 3]]);
    queue.add(3, [[50, 52]]);
    const order = [];
    for (let next = queue.next(); next !== null; next = queue.next()) {
      order.push([next.peerId, next.index]);
    }
    expect(order).toEqual([
      [2, 0],
      [3, 50],
      [2, 1],
      [3, 51],
      [2, 2],
    ]);
    expect(queue.takeDrained().sort()).toEqual([2, 3]);
    expect(queue.takeDrained()).toEqual([]);
  });

  it('remembers an empty request so FILE_DONE is sent again', () => {
    const queue = new ResendQueue(10);
    queue.add(4, []);
    expect(queue.next()).toBeNull();
    expect(queue.takeDrained()).toEqual([4]);
  });
});
