import { describe, expect, it } from 'vitest';

import { after, file, hostRoom, LIMITS } from '../room/room.fixture';
import { announcedSoFar, checkSelection } from './check-selection';

const picked = (...sizes: number[]) =>
  sizes.map((size, i) => new File([new Uint8Array(size)], `${String(i)}.jpg`));
const NOTHING = { files: 0, bytes: 0 };

describe('checkSelection', () => {
  it('keeps files within the limits', () => {
    const selection = checkSelection(picked(1000, 500), LIMITS, NOTHING);
    expect(selection).toMatchObject({ tooLarge: 0, tooMany: 0, overTotal: 0 });
    expect(selection.files).toHaveLength(2);
  });

  it('says why each other file was left out', () => {
    const selection = checkSelection(picked(1001, 900, 900, 900, 10, 10, 10), LIMITS, NOTHING);
    expect(selection).toMatchObject({ tooLarge: 1, overTotal: 1, tooMany: 1 });
    expect(selection.files.map((f) => f.size)).toEqual([900, 900, 10, 10]);
  });

  it('counts what the room has announced already', () => {
    const room = after(
      hostRoom(),
      { type: 'file_announced', file: file('a', 800), targets: [2] },
      { type: 'file_offered', from: 2, file: file('b', 700) },
    );
    expect(announcedSoFar(room)).toEqual({ files: 2, bytes: 1500 });
    expect(checkSelection(picked(600), LIMITS, announcedSoFar(room)).overTotal).toBe(1);
  });
});
