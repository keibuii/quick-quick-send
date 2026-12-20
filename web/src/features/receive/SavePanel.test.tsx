// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { FileId } from '../../core/protocol';
import { RoomStoreContext } from '../room/context';
import { file } from '../room/room.fixture';
import type { RoomStore } from '../room/store';
import { SavePanel } from './SavePanel';

const IPHONE = 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X)';
const PHOTOS = [file('a'), file('b')];
const PDF = { ...file('c'), name: 'c.pdf', mime: 'application/pdf' };
const PDFS = [PDF, { ...PDF, ...file('d'), name: 'd.pdf', mime: 'application/pdf' }];
const FILES_HINT = 'Ở bảng sắp hiện, chọn Lưu vào Tệp.';

const rooms = {
  openReceived: (_room: string, id: FileId) => Promise.resolve(new File([id], `${id}.jpg`)),
  zipReceived: () => Promise.resolve(new File(['zip'], 'QuickQuickSend-4821.zip')),
} as unknown as RoomStore;

function Panel({ files }: { files: typeof PHOTOS }) {
  const [saved, setSaved] = useState<readonly FileId[]>([]);
  return (
    <SavePanel
      roomCode="4821"
      files={files.map((info) => ({ info, saved: saved.includes(info.fileId) }))}
      onSaved={(ids) => {
        setSaved((before) => [...before, ...ids]);
      }}
    />
  );
}

function show(files: typeof PHOTOS) {
  render(
    <RoomStoreContext value={rooms}>
      <Panel files={files} />
    </RoomStoreContext>,
  );
}

const buttons = () => screen.getAllByRole('button').map((b) => b.textContent);
const click = (name: string) => fireEvent.click(screen.getByRole('button', { name }));

/** Names of the files handed to the browser as downloads. */
let downloads: string[];

beforeEach(() => {
  downloads = [];
  vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (
    this: HTMLAnchorElement,
  ) {
    downloads.push(this.download);
  });
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe('on computers and Android', () => {
  it('saves one file per tap, as often as wanted', async () => {
    show(PHOTOS);
    expect(screen.getByText('Đã nhận, chưa lưu vào máy')).toBeTruthy();
    click('Lưu từng file');
    click('Lưu a.jpg');
    fireEvent.click(await screen.findByRole('button', { name: 'Lưu lại a.jpg' }));
    await waitFor(() => {
      expect(downloads).toEqual(['a.jpg', 'a.jpg']);
    });
    expect(screen.getByText('Đã bấm lưu 1/2 file')).toBeTruthy();
    expect(screen.getByText('Còn 1 file chưa lưu')).toBeTruthy();
  });

  it('offers everything as one archive, and again after that', async () => {
    show(PHOTOS);
    click('Tải 1 file .zip');
    await screen.findByText('Đã chuyển sang trình duyệt');
    expect(downloads).toEqual(['QuickQuickSend-4821.zip']);
    expect(buttons()).toEqual(['Lưu từng file', 'Tải lại file .zip']);
  });

  it('needs one button for a single file', async () => {
    show([PDF]);
    expect(buttons()).toEqual(['Lưu 1 file']);
    click('Lưu 1 file');
    await screen.findByRole('button', { name: 'Lưu lại' });
    expect(downloads).toHaveLength(1);
  });
});

describe('on an iPhone', () => {
  const share = vi.fn<(data: { files: File[] }) => Promise<void>>();

  beforeEach(() => {
    share.mockReset().mockResolvedValue();
    vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(IPHONE);
    Object.assign(navigator, { share, canShare: () => true });
  });

  it('shares photos and other files separately, unsaved ones first', async () => {
    show([...PHOTOS, ...PDFS]);
    expect(buttons()).toEqual(['Lưu 2 ảnh và video', 'Lưu 2 file khác', 'Lưu từng file']);
    expect(screen.queryByText(FILES_HINT)).toBeNull();
    click('Lưu 2 ảnh và video');
    await screen.findByText('Còn 2 file chưa lưu');
    expect(share.mock.calls[0]?.[0].files.map((f) => f.name)).toEqual(['a.jpg', 'b.jpg']);
    expect(buttons()).toEqual(['Lưu 2 file khác', 'Lưu lại ảnh và video', 'Lưu từng file']);
    expect(screen.getByText(FILES_HINT)).toBeTruthy();
    click('Lưu 2 file khác');
    await screen.findByText('Đã chuyển 4 file');
    expect(share.mock.calls[1]?.[0].files).toHaveLength(2);
    expect(buttons()).toEqual(['Lưu lại ảnh và video', 'Lưu lại 2 file khác', 'Lưu từng file']);
  });

  it('shares documents together and never offers a .zip', () => {
    show(PDFS);
    expect(buttons()).toEqual(['Lưu 2 file', 'Lưu từng file']);
    expect(screen.getByText(FILES_HINT)).toBeTruthy();
    click('Lưu từng file');
    expect(screen.queryByRole('button', { name: /zip/ })).toBeNull();
  });

  it('can save again when the share sheet never answers', async () => {
    share.mockReturnValueOnce(new Promise(() => undefined));
    show(PHOTOS);
    click('Lưu 2 ảnh và video');
    await waitFor(() => {
      expect(share).toHaveBeenCalledTimes(1);
    });
    click('Lưu 2 ảnh và video');
    await screen.findByText('Đã chuyển 2 file');
  });

  it('falls back to one by one when the files cannot be shared together', async () => {
    share.mockRejectedValue(new DOMException('', 'InvalidStateError'));
    show(PHOTOS);
    click('Lưu 2 ảnh và video');
    await screen.findByRole('alert');
    expect(buttons()).toEqual(['Lưu từng file', 'Lưu 2 ảnh và video']);
    click('Lưu từng file');
    expect(screen.queryByRole('alert')).toBeNull();
    click('Lưu a.jpg');
    await screen.findByText('Còn 1 file chưa lưu');
    expect(downloads).toEqual(['a.jpg']);
  });

  it('keeps files unsaved when the share sheet is closed', async () => {
    share.mockRejectedValue(new DOMException('', 'AbortError'));
    show([PDF]);
    click('Lưu 1 file');
    await waitFor(() => {
      expect(share).toHaveBeenCalled();
    });
    expect(buttons()).toEqual(['Lưu 1 file']);
    expect(screen.queryByRole('alert')).toBeNull();
  });
});
