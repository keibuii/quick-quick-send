// @vitest-environment happy-dom
import { act, cleanup, renderHook, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { withoutRooms } from '../core/client';
import { useAppUpdate } from './use-app-update';

interface Options {
  onRegisteredSW: (url: string, registration: unknown) => void;
  onNeedReload: () => void;
}

interface FakeServiceWorker {
  waiting: boolean;
  activate: () => Promise<void>;
  options: Options | null;
}

const sw = vi.hoisted((): FakeServiceWorker => ({
  waiting: false,
  activate: vi.fn(() => Promise.resolve()),
  options: null,
}));

vi.mock('virtual:pwa-register/react', () => ({
  useRegisterSW: (options: Options) => {
    sw.options ??= options;
    return { needRefresh: [sw.waiting], updateServiceWorker: sw.activate };
  },
}));
vi.mock('../core/client', () => ({ withoutRooms: vi.fn() }));

const options = () => {
  if (sw.options === null) {
    throw new Error('not registered');
  }
  return sw.options;
};
const reload = vi.fn();

function comeBack() {
  act(() => {
    document.dispatchEvent(new Event('visibilitychange'));
  });
}

beforeEach(() => {
  sw.waiting = true;
  sw.options = null;
  vi.mocked(sw.activate).mockClear();
  reload.mockClear();
  vi.spyOn(location, 'reload').mockImplementation(reload);
  vi.mocked(withoutRooms)
    .mockReset()
    .mockImplementation((work) => work());
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe('useAppUpdate', () => {
  it('switches to a waiting version and reloads', async () => {
    renderHook(() => {
      useAppUpdate(true);
    });
    await waitFor(() => {
      expect(sw.activate).toHaveBeenCalledTimes(1);
    });
    act(() => {
      options().onNeedReload();
    });
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it('waits until this tab is idle', async () => {
    const { rerender } = renderHook(
      ({ idle }) => {
        useAppUpdate(idle);
      },
      { initialProps: { idle: false } },
    );
    expect(withoutRooms).not.toHaveBeenCalled();
    rerender({ idle: true });
    await waitFor(() => {
      expect(sw.activate).toHaveBeenCalledTimes(1);
    });
  });

  it('stops waiting for other rooms when this tab gets busy', () => {
    vi.mocked(withoutRooms).mockReturnValue(new Promise(() => undefined));
    const { rerender } = renderHook(
      ({ idle }) => {
        useAppUpdate(idle);
      },
      { initialProps: { idle: true } },
    );
    const signal = vi.mocked(withoutRooms).mock.calls[0]?.[1];
    expect(signal?.aborted).toBe(false);
    rerender({ idle: false });
    expect(signal?.aborted).toBe(true);
    expect(sw.activate).not.toHaveBeenCalled();
  });

  it('follows another tab only once idle', () => {
    const { rerender } = renderHook(
      ({ idle }) => {
        useAppUpdate(idle);
      },
      { initialProps: { idle: false } },
    );
    act(() => {
      options().onNeedReload();
    });
    expect(reload).not.toHaveBeenCalled();
    rerender({ idle: true });
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it('looks for a new version when the user comes back', () => {
    sw.waiting = false;
    const update = vi.fn(() => Promise.reject(new Error('offline')));
    renderHook(() => {
      useAppUpdate(true);
    });
    options().onRegisteredSW('sw.js', { update });
    expect(update).not.toHaveBeenCalled();
    comeBack();
    expect(update).toHaveBeenCalledTimes(1);
  });
});
