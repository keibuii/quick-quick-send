// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';

import type { RoomEvent } from '../../core/session';
import { RoomStoreContext } from '../room/context';
import { after, file, hostRoom, id, sendProgressEvent } from '../room/room.fixture';
import type { RoomStore } from '../room/store';
import { StopSendingSheet } from './StopSendingSheet';

const announced = (name: string): RoomEvent => ({
  type: 'file_announced',
  file: file(name),
  targets: [2],
});
const sending = after(
  hostRoom(),
  announced('a'),
  announced('b'),
  announced('done'),
  sendProgressEvent('done', 10, [2, 'verified', 10]),
);

function show(room = sending) {
  const dropFiles = vi.fn(() => Promise.resolve());
  const onClose = vi.fn();
  render(
    <RoomStoreContext value={{ dropFiles } as unknown as RoomStore}>
      <StopSendingSheet room={room} onClose={onClose} />
    </RoomStoreContext>,
  );
  return { dropFiles, onClose };
}

const click = (name: string) => fireEvent.click(screen.getByRole('button', { name }));

afterEach(cleanup);

describe('StopSendingSheet', () => {
  it('stops one file, or all that are not delivered yet', () => {
    const { dropFiles } = show();
    expect(screen.queryByText('done.jpg')).toBeNull();
    click('Hủy gửi a.jpg');
    expect(dropFiles).toHaveBeenLastCalledWith([id('a')]);
    click('Hủy gửi 2 file');
    expect(dropFiles).toHaveBeenLastCalledWith([id('a'), id('b')]);
  });

  it('closes once nothing is being sent', () => {
    expect(show(hostRoom()).onClose).toHaveBeenCalled();
  });
});
