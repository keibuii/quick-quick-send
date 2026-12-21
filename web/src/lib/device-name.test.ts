import { describe, expect, it } from 'vitest';

import { cleanDeviceName } from './device-name';

describe('cleanDeviceName', () => {
  it('trims, joins spaces and cuts long names', () => {
    expect(cleanDeviceName('  Máy \n  của\tLan ')).toBe('Máy của Lan');
    expect(Array.from(cleanDeviceName('🐼'.repeat(40)))).toHaveLength(24);
  });

  it('removes hidden and reordering characters', () => {
    expect(cleanDeviceName('Lan\u202efdp.exe')).toBe('Lanfdp.exe');
    expect(cleanDeviceName('a\u200bb\ufeffc\u0007')).toBe('abc');
  });
});
