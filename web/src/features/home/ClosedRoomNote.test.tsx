// @vitest-environment happy-dom
import { cleanup, render, screen } from '@testing-library/react';
import { afterEach, expect, it } from 'vitest';

import { LIMITS } from '../room/room.fixture';
import type { EndedRoom } from '../room/store';
import { ClosedRoomNote } from './ClosedRoomNote';

afterEach(cleanup);

const host: EndedRoom = {
  roomCode: '4821',
  role: 'host',
  createdAt: 1,
  limits: LIMITS,
  seat: 'closed',
  files: 0,
};
const member: EndedRoom = { ...host, role: 'member', files: 24 };

function note(room: EndedRoom): string | null {
  render(<ClosedRoomNote room={room} onViewFiles={() => undefined} />);
  return screen.getByRole('status').textContent;
}

it('tells the host why the room closed', () => {
  expect(note(host)).toBe(
    'Phòng 4821 đã đóng vì bạn vắng mặt quá 10 phút, hoặc máy chủ đã khởi động lại.',
  );
  expect(screen.queryByRole('button')).toBeNull();
});

it('gives no reason it does not know', () => {
  expect(note({ ...host, limits: null })).toBe('Phòng 4821 đã đóng.');
});

it('points a member to the files that arrived', () => {
  expect(note(member)).toBe('Phòng 4821 đã đóng. 24 file đã nhận vẫn còn trên máy.');
  expect(screen.getByRole('button').textContent).toBe('Xem 24 file');
});

it('does not claim that an open room has closed', () => {
  expect(note({ ...member, seat: 'lost', files: 0 })).toBe(
    'Bạn đã ra khỏi phòng 4821 vì bạn vắng mặt quá 10 phút.',
  );
});
