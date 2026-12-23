// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

import { RoomStoreContext } from '../room/context';
import { file } from '../room/room.fixture';
import type { IncomingFile } from '../room/state';
import type { RoomStore } from '../room/store';
import { OfferPicker } from './OfferPicker';

const WARNING = /setup\.exe có thể chạy chương trình/;

const store = {} as unknown as RoomStore;

function offer(id: string, name: string) {
  return { info: { ...file(id), name }, from: 1 } as IncomingFile;
}

function show(offers: IncomingFile[]) {
  render(
    <RoomStoreContext value={store}>
      <OfferPicker offers={offers} />
    </RoomStoreContext>,
  );
}

beforeEach(() => {
  vi.stubGlobal('navigator', { storage: { estimate: () => Promise.resolve({}) } });
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

it('warns about a program for as long as it is chosen', () => {
  show([offer('a', 'photo.jpg'), offer('b', 'setup.exe')]);
  expect(screen.getByText(WARNING)).toBeTruthy();
  fireEvent.click(screen.getByRole('checkbox', { name: 'Nhận setup.exe' }));
  expect(screen.queryByText(WARNING)).toBeNull();
});

it('says nothing about ordinary files', () => {
  show([offer('a', 'photo.jpg')]);
  expect(screen.queryByText(/có thể chạy chương trình/)).toBeNull();
});
