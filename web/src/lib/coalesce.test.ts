import { afterEach, describe, expect, it, vi } from 'vitest';

import { Coalescer } from './coalesce';

afterEach(() => {
  vi.useRealTimers();
});

describe('Coalescer', () => {
  it('runs many requests as one task per interval', async () => {
    vi.useFakeTimers();
    const task = vi.fn(() => Promise.resolve());
    const saver = new Coalescer(1000, task);
    for (let i = 0; i < 50; i += 1) {
      saver.request();
    }
    expect(task).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1000);
    expect(task).toHaveBeenCalledTimes(1);
    saver.request();
    await saver.flush();
    expect(task).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(5000);
    expect(task).toHaveBeenCalledTimes(2);
  });
});
