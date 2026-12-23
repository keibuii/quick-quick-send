import { describe, expect, it } from 'vitest';

import { isExecutable } from './executable';

describe('isExecutable', () => {
  it.each(['setup.exe', 'invoice.pdf.exe', 'GAME.APK', 'a.exe. ', 'run.sh', '.bat'])(
    'warns about %s',
    (name) => {
      expect(isExecutable(name)).toBe(true);
    },
  );

  it.each(['photo.jpg', 'exe', 'setup.exe.zip', 'exe.pdf', 'notes', ''])('lets %s pass', (name) => {
    expect(isExecutable(name)).toBe(false);
  });
});
