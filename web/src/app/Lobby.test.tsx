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

function renderLobby(store: Partial<RoomStore>) {
  render(
    <RoomStoreContext value={store as RoomStore}>
      <Lobby
        entry={{ target: null, saved: null, ended: null }}
        onEntered={() => undefined}
        onHome={() => undefined}
      />
    </RoomStoreContext>,
  );
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

it('goes home from the code screen when the camera was refused', async () => {
  renderLobby({});
  click('Quét QR');
  await screen.findByText('App chưa dùng được camera. Nhập mã cũng vào được phòng.');
  click('Quay lại');
  await act(() => Promise.resolve());
  expect(screen.getByRole('button', { name: 'Tạo phòng' })).toBeDefined();
  expect(startCamera).toHaveBeenCalledOnce();
});

it('says that too many rooms are open, not that the day is used up', async () => {
  renderLobby({
    create: () => Promise.resolve({ code: 'IP_QUOTA_EXCEEDED', message: 'too many open rooms' }),
  });
  click('Tạo phòng');
  await screen.findByText('Đang mở quá nhiều phòng');
  expect(screen.queryByText('Hết lượt gửi hôm nay')).toBeNull();
});
