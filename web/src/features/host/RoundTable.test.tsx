// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';

import { after, file, hostRoom, peerJoined, sendProgressEvent } from '../room/room.fixture';
import { RoundTable } from './RoundTable';

afterEach(cleanup);

it('offers to stop sending only while files are on their way', () => {
  const sending = after(hostRoom(), peerJoined(2), {
    type: 'file_announced',
    file: file('a'),
    targets: [2],
  });
  const onStop = vi.fn();
  const table = (room: typeof sending) => (
    <RoundTable room={room} onOpenPeer={() => undefined} onStop={onStop} />
  );
  const { rerender } = render(table(sending));
  fireEvent.click(screen.getByRole('button', { name: 'Hủy gửi file' }));
  expect(onStop).toHaveBeenCalledOnce();
  rerender(table(after(sending, sendProgressEvent('a', 10, [2, 'verified', 10]))));
  expect(screen.queryByRole('button', { name: 'Hủy gửi file' })).toBeNull();
});
