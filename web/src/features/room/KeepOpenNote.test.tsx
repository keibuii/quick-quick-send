// @vitest-environment happy-dom
import { act, cleanup, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { KeepOpenNote } from './KeepOpenNote';

const IPHONE = 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X)';

function showPage(visibility: DocumentVisibilityState) {
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue(visibility);
  act(() => {
    document.dispatchEvent(new Event('visibilitychange'));
  });
}

function fakeWakeLock() {
  const release = vi.fn(() => Promise.resolve());
  const request = vi.fn(() => Promise.resolve({ release }));
  Object.defineProperty(navigator, 'wakeLock', { value: { request }, configurable: true });
  return { request, release };
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe('KeepOpenNote', () => {
  it('asks phone users not to switch apps, and says so when they did', () => {
    fakeWakeLock();
    vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(IPHONE);
    render(<KeepOpenNote activity="sending" keepAwake={false} />);
    expect(screen.getByRole('status').textContent).toContain('đừng chuyển app');
    showPage('hidden');
    showPage('visible');
    expect(screen.getByRole('status').textContent).toContain('Vừa tạm dừng');
  });

  it('keeps the screen on and asks again after the page was hidden', async () => {
    const { request, release } = fakeWakeLock();
    const { unmount } = render(<KeepOpenNote activity="receiving" keepAwake />);
    expect(request).toHaveBeenCalledTimes(1);
    showPage('hidden');
    expect(request).toHaveBeenCalledTimes(1);
    showPage('visible');
    expect(request).toHaveBeenCalledTimes(2);
    await act(() => Promise.resolve());
    unmount();
    expect(release).toHaveBeenCalled();
  });

  it('leaves the screen alone when the setting is off', () => {
    const { request } = fakeWakeLock();
    render(<KeepOpenNote activity="receiving" keepAwake={false} />);
    expect(request).not.toHaveBeenCalled();
  });
});
