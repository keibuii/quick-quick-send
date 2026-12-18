import { describe, expect, it } from 'vitest';

import { fromHex, toHex } from './hex';

describe('hex', () => {
  it('round-trips bytes as lowercase pairs', () => {
    const bytes = Uint8Array.of(0, 1, 0xab, 0xff);
    expect(toHex(bytes)).toBe('0001abff');
    expect(fromHex('0001abff')).toEqual(bytes);
    expect(fromHex('')).toEqual(new Uint8Array());
  });

  it('rejects odd lengths, uppercase and non-hex', () => {
    expect(fromHex('abc')).toBeNull();
    expect(fromHex('AB')).toBeNull();
    expect(fromHex('zz')).toBeNull();
  });
});
