import { expect, it, vi } from 'vitest';

import { lockRoom, withoutRooms } from './room-lock';

it('lets one holder at a time have a room', async () => {
  const release = await lockRoom();
  expect(release).not.toBeNull();
  expect(await lockRoom()).toBeNull();

  release?.();
  await new Promise((resolve) => setTimeout(resolve, 5));
  const next = await lockRoom();
  expect(next).not.toBeNull();
  next?.();
});

it('runs work only once the open room is gone', async () => {
  const release = await lockRoom();
  const work = vi.fn(() => Promise.resolve());
  const done = withoutRooms(work, new AbortController().signal);
  expect(work).not.toHaveBeenCalled();
  release?.();
  await done;
  expect(work).toHaveBeenCalledTimes(1);
});

it('gives up waiting when told to', async () => {
  const release = await lockRoom();
  const work = vi.fn(() => Promise.resolve());
  const stop = new AbortController();
  const done = withoutRooms(work, stop.signal);
  stop.abort();
  await expect(done).rejects.toThrow();
  release?.();
  expect(work).not.toHaveBeenCalled();
});
