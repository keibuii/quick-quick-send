import { expect, it } from 'vitest';

import { lockRoom } from './room-lock';

it('gives a room to one holder at a time', async () => {
  const release = await lockRoom('4821');
  expect(release).not.toBeNull();
  expect(await lockRoom('4821')).toBeNull();
  expect(await lockRoom('1111')).not.toBeNull();

  release?.();
  await new Promise((resolve) => setTimeout(resolve, 5));
  expect(await lockRoom('4821')).not.toBeNull();
});
