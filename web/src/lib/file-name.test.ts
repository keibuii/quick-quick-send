import { describe, expect, it } from 'vitest';

import { portableName, uniqueFileNames } from './file-name';

describe('portableName', () => {
  it.each([
    ['ảnh cưới 1.jpg', 'ảnh cưới 1.jpg'],
    ['../../etc/passwd', '_.._etc_passwd'],
    ['C:\\a?.txt', 'C__a_.txt'],
    ['.hidden', 'hidden'],
    ['..', 'file'],
    ['', 'file'],
  ])('%j becomes %j', (name, safe) => {
    expect(portableName(name)).toBe(safe);
  });
});

describe('uniqueFileNames', () => {
  it('numbers repeated names, ignoring case, before the extension', () => {
    expect(uniqueFileNames(['a.jpg', 'A.jpg', 'a (1).jpg', 'a', 'a'])).toEqual([
      'a.jpg',
      'A (1).jpg',
      'a (1) (1).jpg',
      'a',
      'a (1)',
    ]);
  });
});
