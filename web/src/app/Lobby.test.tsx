// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

import { RoomStoreContext } from '../features/room/context';
import type { RoomStore } from '../features/room/store';
import { startCamera } from '../features/join/qr-camera';
import { Lobby } from './Lobby';

vi.mock('../features/join/qr-camera', () => ({
  startCamera: vi.fn(() => Promise.reject(new Error('not allowed'))),
  readCodes: vi.fn(),
}));

const click = (name: string) => fireEvent.click(screen.getByRole('button', { name }));

beforeEach(() => {
  vi.spyOn(history, 'back').mockImplementation(() => {
    window.dispatchEvent(new PopStateEvent('popstate'));
  });
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

it('goes home from the code screen when the camera was refused', async () => {
  render(
    <RoomStoreContext value={{} as unknown as RoomStore}>
      <Lobby
        entry={{ target: null, saved: null, ended: null }}
        onEntered={() => undefined}
        onHome={() => undefined}
      />
    </RoomStoreContext>,
  );
  click('Quét QR');
  await screen.findByText('App chưa dùng được camera. Nhập mã cũng vào được phòng.');
  click('Quay lại');
  await act(() => Promise.resolve());
  expect(screen.getByRole('button', { name: 'Tạo phòng' })).toBeDefined();
  expect(startCamera).toHaveBeenCalledOnce();
});
