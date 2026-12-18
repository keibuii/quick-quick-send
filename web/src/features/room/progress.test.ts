import { describe, expect, it } from 'vitest';

import {
  isSending,
  peerProgress,
  percent,
  receiveProgress,
  sendProgress,
  type Progress,
} from './progress';
import { after, file, hostRoom, memberRoom, sendProgressEvent, id } from './room.fixture';

const twoFiles = () =>
  after(
    hostRoom(),
    { type: 'file_announced', file: file('a', 100), targets: [2, 3] },
    { type: 'file_announced', file: file('b', 300), targets: [2, 3] },
  );

describe('sending', () => {
  it('counts files and bytes for each member', () => {
    const room = after(
      twoFiles(),
      sendProgressEvent('a', 10, [2, 'verified', 10], [3, 'receiving', 5]),
      sendProgressEvent('b', 15, [2, 'receiving', 15], [3, 'pending', 0]),
    );
    expect(peerProgress(room, 2)).toEqual({ files: 2, filesDone: 1, bytes: 400, bytesDone: 250 });
    expect(peerProgress(room, 3)).toEqual({ files: 2, filesDone: 0, bytes: 400, bytesDone: 50 });
    expect(sendProgress(room)).toEqual({ files: 2, filesDone: 0, bytes: 400, bytesDone: 250 });
  });

  it('leaves out files a member turned down', () => {
    const room = after(
      twoFiles(),
      sendProgressEvent('b', 0, [2, 'rejected', 0], [3, 'pending', 0]),
    );
    expect(peerProgress(room, 2).files).toBe(1);
    expect(sendProgress(room).files).toBe(2);
  });

  it('is over once everyone who wanted the files has them', () => {
    const started = twoFiles();
    expect(isSending(started)).toBe(true);
    const done = after(
      started,
      sendProgressEvent('a', 10, [2, 'verified', 10], [3, 'rejected', 0]),
      sendProgressEvent('b', 30, [2, 'verified', 30], [3, 'rejected', 0]),
    );
    expect(isSending(done)).toBe(false);
    expect(percent(sendProgress(done))).toBe(100);
  });
});

describe('receiving', () => {
  it('counts accepted files only, per sender or in all', () => {
    const room = after(
      memberRoom(),
      { type: 'file_offered', from: 1, file: file('a') },
      { type: 'file_offered', from: 1, file: file('b') },
      { type: 'receive_progress', fileId: id('a'), received: 4, state: 'receiving' },
    );
    const expected = { files: 1, filesDone: 0, bytes: 100, bytesDone: 40 };
    expect(receiveProgress(room)).toEqual(expected);
    expect(receiveProgress(room, 1)).toEqual(expected);
    expect(receiveProgress(room, 2).files).toBe(0);
  });
});

describe('percent', () => {
  const progress = (change: Partial<Progress>): Progress => ({
    files: 2,
    filesDone: 0,
    bytes: 1000,
    bytesDone: 0,
    ...change,
  });

  it('reaches 100 only when every file is checked', () => {
    expect(percent(progress({ bytesDone: 1000, filesDone: 1 }))).toBe(99);
    expect(percent(progress({ bytesDone: 1000, filesDone: 2 }))).toBe(100);
  });

  it('copes with nothing and with empty files', () => {
    expect(percent(progress({ files: 0, bytes: 0 }))).toBe(0);
    expect(percent(progress({ files: 1, bytes: 0, filesDone: 1 }))).toBe(100);
  });
});
