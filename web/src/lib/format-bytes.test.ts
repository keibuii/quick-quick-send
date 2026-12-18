import { describe, expect, it } from 'vitest';

import { formatBytes } from './format-bytes';

describe('formatBytes', () => {
  it('keeps small counts in bytes', () => {
    expect(formatBytes(0)).toBe('0 B');
    expect(formatBytes(1023)).toBe('1.023 B');
  });

  it('steps by 1024 with a Vietnamese decimal comma', () => {
    expect(formatBytes(1536)).toBe('1,5 KB');
    expect(formatBytes(4 * 1024 * 1024)).toBe('4 MB');
    expect(formatBytes(2 * 1024 ** 3)).toBe('2 GB');
  });

  it('stops at the largest unit', () => {
    expect(formatBytes(3 * 1024 ** 5)).toBe('3.072 TB');
  });

  it('rejects values that are not byte counts', () => {
    expect(() => formatBytes(-1)).toThrow(RangeError);
    expect(() => formatBytes(Number.NaN)).toThrow(RangeError);
  });
});
