// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { FileId } from '../../core/protocol';
import { RoomStoreContext } from '../room/context';
import { file } from '../room/room.fixture';
import type { SaveStatus } from '../room/state';
import type { RoomStore } from '../room/store';
import { SaveFolderContext } from './folder-context';
import { folderClient, MemoryFolder } from './folder.fixture';
import { SaveFolder } from './save-folder';
import { SavePanel } from './SavePanel';

const IPHONE = 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X)';
const PHOTOS = [file('a'), file('b')];
const PDF = { ...file('c'), name: 'c.pdf', mime: 'application/pdf' };

const rooms = {
  openReceived: (_room: string, id: FileId) => Promise.resolve(new File([id], `${id}.jpg`)),
  zipReceived: () => Promise.resolve(new File(['zip'], 'QuicQuicSend-4821.zip')),
} as unknown as RoomStore;

function Panel({ files, auto }: { files: typeof PHOTOS; auto: boolean }) {
  const [saved, setSaved] = useState<ReadonlyMap<FileId, SaveStatus>>(new Map());
  return (
    <SavePanel
      auto={auto}
      roomCode="4821"
      files={files.map((info) => ({ info, saved: saved.get(info.fileId) ?? 'unsaved' }))}
      onStatus={(ids, status) => {
        setSaved((before) => new Map([...before, ...ids.map((id) => [id, status] as const)]));
      }}
    />
  );
}

async function show(files: typeof PHOTOS, disk?: MemoryFolder, stored = false, auto = false) {
  const folder = disk?.asFolder() ?? null;
  const picker = folder === null ? undefined : () => Promise.resolve(folder);
  const store = new SaveFolder(folderClient(stored ? folder : null).client, picker);
  await store.load();
  render(
    <RoomStoreContext value={rooms}>
      <SaveFolderContext value={store}>
        <Panel files={files} auto={auto} />
      </SaveFolderContext>
    </RoomStoreContext>,
  );
}

const button = (name: string) => screen.getByRole('button', { name });
const click = (name: string) => fireEvent.click(button(name));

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

describe('where downloads are the only way', () => {
  it('saves one file per tap and never claims that it was saved', async () => {
    await show(PHOTOS);
    expect(screen.getByText('Đã nhận, chưa lưu vào máy')).toBeTruthy();
    click('Lưu từng file');
    click('Lưu a.jpg');
    await screen.findByRole('button', { name: 'Lưu lại a.jpg' });
    expect(downloads).toEqual(['a.jpg']);
    expect(screen.getByText('Đã bấm lưu 1/2 file')).toBeTruthy();
    expect(screen.queryByText(/^Đã lưu/)).toBeNull();
  });

  it('offers everything as one archive', async () => {
    await show(PHOTOS);
    click('Tải 1 file .zip');
    await screen.findByText('Đã chuyển sang trình duyệt');
    expect(downloads).toEqual(['QuicQuicSend-4821.zip']);
    expect(button('Tải lại file .zip')).toBeTruthy();
  });

  it('downloads a single file at once', async () => {
    await show([PDF]);
    click('Lưu 1 file');
    await screen.findByText('Đã chuyển sang trình duyệt');
    expect(downloads).toHaveLength(1);
  });
});

describe('where a folder can be chosen', () => {
  it('asks for it once, then writes every file there', async () => {
    const disk = new MemoryFolder();
    await show(PHOTOS, disk);
    click('Lưu 2 file');
    click('Chọn thư mục');
    await screen.findByText('Đã lưu 2 file');
    expect([...disk.files.keys()]).toEqual(['a.jpg', 'b.jpg']);
    expect(downloads).toEqual([]);
  });

  it('writes by itself once allowed, each file only once', async () => {
    const disk = new MemoryFolder();
    await show(PHOTOS, disk, true, true);
    await screen.findByText('Đã lưu 2 file');
    expect([...disk.files.keys()]).toEqual(['a.jpg', 'b.jpg']);
  });

  it('waits for a tap while the browser would ask', async () => {
    const disk = new MemoryFolder();
    disk.permission = 'prompt';
    await show(PHOTOS, disk, true, true);
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(disk.files.size).toBe(0);
    disk.permission = 'granted';
    click('Lưu 2 file');
    await screen.findByText('Đã lưu 2 file');
  });

  it('still saves one by one while writing to the folder hangs', async () => {
    const disk = new MemoryFolder();
    disk.getFileHandle = () => new Promise<never>(() => undefined);
    await show(PHOTOS, disk, true, true);
    await screen.findByRole('button', { name: 'Đang lưu' });
    click('Lưu từng file');
    click('Lưu a.jpg');
    await screen.findByRole('button', { name: 'Lưu lại a.jpg' });
    expect(downloads).toEqual(['a.jpg']);
  });

  it('says which files are left when one cannot be written', async () => {
    const disk = new MemoryFolder();
    disk.broken.add('b.jpg');
    await show(PHOTOS, disk, true, true);
    await screen.findByText('Còn 1 file chưa lưu');
    expect(screen.getByRole('alert')).toBeTruthy();
    expect([...disk.files.keys()]).toEqual(['a.jpg']);
  });
});

describe('on an iPhone', () => {
  const share = vi.fn<(data: { files: File[] }) => Promise<void>>();

  beforeEach(() => {
    share.mockReset().mockResolvedValue();
    vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(IPHONE);
    Object.assign(navigator, { share, canShare: () => true });
  });

  it('saves photos and other files apart, since the photo library takes only photos', async () => {
    await show([...PHOTOS, PDF]);
    expect(button('Lưu 1 file khác')).toBeTruthy();
    click('Lưu 2 ảnh và video');
    await screen.findByText('Còn 1 file chưa lưu');
    expect(share.mock.calls[0]?.[0].files.map((f) => f.name)).toEqual(['a.jpg', 'b.jpg']);
    expect(screen.getByText('Ở bảng sắp hiện, chọn Lưu vào Tệp.')).toBeTruthy();
    expect(button('Lưu lại ảnh và video')).toBeTruthy();
  });

  it('can save again when the share sheet never answers', async () => {
    share.mockReturnValueOnce(new Promise(() => undefined));
    await show(PHOTOS);
    click('Lưu 2 file');
    await waitFor(() => {
      expect(share).toHaveBeenCalledTimes(1);
    });
    fireEvent.click(await screen.findByRole('button', { name: 'Lưu 2 file' }));
    await screen.findByText('Đã chuyển 2 file');
    expect(share).toHaveBeenCalledTimes(2);
  });

  it('offers other ways while the browser still holds on to an unanswered sheet', async () => {
    share.mockRejectedValue(new DOMException('', 'InvalidStateError'));
    await show(PHOTOS);
    click('Lưu 2 file');
    await screen.findByRole('alert');
    click('Lưu từng file');
    click('Lưu a.jpg');
    await screen.findByRole('button', { name: 'Lưu lại a.jpg' });
    expect(downloads).toEqual(['a.jpg']);
  });

  it('keeps files unsaved when the share sheet is closed', async () => {
    share.mockRejectedValue(new DOMException('', 'AbortError'));
    await show(PHOTOS);
    click('Lưu 2 file');
    await waitFor(() => {
      expect(share).toHaveBeenCalled();
    });
    await screen.findByRole('button', { name: 'Lưu 2 file' });
    expect(screen.queryByRole('alert')).toBeNull();
  });
});
