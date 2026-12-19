import { describe, expect, it } from 'vitest';

import { folderClient, MemoryFolder } from './folder.fixture';
import { SaveFolder } from './save-folder';

async function opened() {
  const disk = new MemoryFolder();
  const { client, state } = folderClient(disk.asFolder());
  const store = new SaveFolder(client, () => Promise.resolve(disk.asFolder()));
  await store.load();
  return { disk, state, store };
}

describe('SaveFolder', () => {
  it('remembers the chosen folder for the next visit', async () => {
    const disk = new MemoryFolder().asFolder();
    const { client } = folderClient();
    const pick = () => Promise.resolve(disk);
    expect(await new SaveFolder(client, pick).pick()).toBe(true);
    const next = new SaveFolder(client, pick);
    await next.load();
    expect(next.get()).toBe(disk);
  });

  it('keeps the old folder when the dialog is closed', async () => {
    const closed = () => Promise.reject(new DOMException('', 'AbortError'));
    const store = new SaveFolder(folderClient().client, closed);
    expect(await store.pick()).toBe(false);
    expect(store.get()).toBeNull();
  });

  it('never replaces a file that is already there', async () => {
    const { disk, store } = await opened();
    disk.files.set('a.jpg', 'old');
    expect(await store.write(new File(['new'], 'a.jpg'))).toBe(true);
    expect([...disk.files]).toEqual([
      ['a.jpg', 'old'],
      ['a (1).jpg', 'new'],
    ]);
  });

  it('leaves no half-written file behind', async () => {
    const { disk, store } = await opened();
    disk.broken.add('a.jpg');
    expect(await store.write(new File(['new'], 'a.jpg'))).toBe(false);
    expect(disk.files.size).toBe(0);
  });

  it('forgets a folder only once it is gone', async () => {
    const { disk, state, store } = await opened();
    await store.forgetIfGone();
    expect(store.get()).not.toBeNull();
    disk.gone = true;
    await store.forgetIfGone();
    expect(store.get()).toBeNull();
    expect(state.stored).toBeNull();
  });
});
