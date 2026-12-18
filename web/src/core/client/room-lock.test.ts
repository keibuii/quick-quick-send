import { expect, it } from 'vitest';

import { lockRoom } from './room-lock';

it('lets one holder at a time have a room', async () => {
  const release = await lockRoom();
  expect(release).not.toBeNull();
  expect(await lockRoom()).toBeNull();

  release?.();
  await new Promise((resolve) => setTimeout(resolve, 5));
  expect(await lockRoom()).not.toBeNull();
});
