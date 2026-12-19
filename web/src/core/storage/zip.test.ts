import { execFile } from 'node:child_process';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { promisify } from 'node:util';

import { describe, expect, it } from 'vitest';

import { zipFiles } from './zip';

const run = promisify(execFile);

/** Reads an archive back with an independent implementation. */
const READ_BACK = `
import sys, json, zipfile
z = zipfile.ZipFile(sys.argv[1])
assert z.testzip() is None
print(json.dumps([[i.filename, z.read(i).decode(), list(i.date_time)] for i in z.infolist()]))
`;

async function unzip(archive: Blob): Promise<unknown> {
  const dir = await mkdtemp(join(tmpdir(), 'qqs-zip-'));
  try {
    const path = join(dir, 'a.zip');
    await writeFile(path, new Uint8Array(await archive.arrayBuffer()));
    const { stdout } = await run('python3', ['-I', '-c', READ_BACK, path]);
    return JSON.parse(stdout);
  } finally {
    await rm(dir, { recursive: true });
  }
}

describe('zipFiles', () => {
  it('keeps bytes, names and times', async () => {
    const lastModified = new Date(2026, 11, 20, 10, 30, 8).getTime();
    const files = [
      new File(['một'], 'ảnh.jpg', { lastModified }),
      new File([''], 'ảnh.jpg', { lastModified }),
      new File(['x'.repeat(100_000)], '../b.txt', { lastModified: 0 }),
    ];
    const time = [2026, 12, 20, 10, 30, 8];
    expect(await unzip(await zipFiles(files))).toEqual([
      ['ảnh.jpg', 'một', time],
      ['ảnh (1).jpg', '', time],
      ['_b.txt', 'x'.repeat(100_000), [1980, 1, 1, 0, 0, 0]],
    ]);
  });
});
