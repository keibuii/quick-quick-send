import { describe, expect, it } from 'vitest';

import { safeFileName } from './manifest';

describe('safeFileName', () => {
  it('removes paths, controls and characters that hide or reorder text', () => {
    expect(safeFileName('../a/b\\c.txt')).toBe('.._a_b_c.txt');
    expect(safeFileName('invoice\u202egpj.exe')).toBe('invoicegpj.exe');
    expect(safeFileName('a\u200bb\u2028c\u0000.png')).toBe('abc.png');
    expect(safeFileName('\u200b')).toBe('file');
  });

  it('shortens long names without splitting a character, keeping the extension', () => {
    const name = safeFileName(`${'🐼'.repeat(300)}.png`);
    expect(Array.from(name)).toHaveLength(255);
    expect(name.endsWith('🐼.png')).toBe(true);
    // A lone surrogate would not survive a round trip through UTF-8.
    expect(new TextDecoder().decode(new TextEncoder().encode(name))).toBe(name);
  });
});
