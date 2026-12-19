// Puts files into one .zip without compressing them: photos and videos do not
// get smaller, and the result can point at the files on disk instead of
// copying them. Format: PKWARE APPNOTE 6.3.

import { createCRC32 } from 'hash-wasm';

import { concatBytes, utf8, type Bytes } from '../../lib/bytes';
import { uniqueFileNames } from '../../lib/file-name';

const MAX_32 = 0xffff_ffff;
const VERSION_ZIP64 = 45;
/** Names are UTF-8. */
const FLAGS = 0x0800;
const ZIP64_EXTRA = 1;

interface Entry {
  name: Bytes;
  size: number;
  crc: number;
  modified: Date;
  offset: number;
}

/** Reads every file once for its checksum. */
export async function zipFiles(files: readonly File[]): Promise<Blob> {
  const names = uniqueFileNames(files.map((f) => f.name));
  const parts: (Bytes | File)[] = [];
  const directory: Bytes[] = [];
  let offset = 0;
  for (const [i, file] of files.entries()) {
    const entry: Entry = {
      name: utf8(names[i] ?? file.name),
      size: file.size,
      crc: await crc32(file),
      modified: new Date(file.lastModified),
      offset,
    };
    const header = localHeader(entry);
    parts.push(header, file);
    directory.push(directoryEntry(entry));
    offset += header.length + file.size;
  }
  const entries = concatBytes(...directory);
  const end = endOfDirectory(files.length, entries.length, offset);
  return new Blob([...parts, entries, end], { type: 'application/zip' });
}

async function crc32(file: File): Promise<number> {
  const hasher = await createCRC32();
  hasher.init();
  const reader = file.stream().getReader();
  for (;;) {
    const { done, value } = await reader.read();
    if (done) {
      return parseInt(hasher.digest('hex'), 16);
    }
    hasher.update(value);
  }
}

function localHeader({ name, size, crc, modified }: Entry): Bytes {
  const large = size >= MAX_32;
  const extra = large ? zip64Extra([size, size]) : new Uint8Array(0);
  const shown = large ? MAX_32 : size;
  return concatBytes(
    u32(0x0403_4b50),
    u16(VERSION_ZIP64, FLAGS, 0, ...dosTime(modified)),
    u32(crc, shown, shown),
    u16(name.length, extra.length),
    name,
    extra,
  );
}

function directoryEntry({ name, size, crc, modified, offset }: Entry): Bytes {
  const large = size >= MAX_32;
  const far = offset >= MAX_32;
  const wide = [...(large ? [size, size] : []), ...(far ? [offset] : [])];
  const extra = wide.length === 0 ? new Uint8Array(0) : zip64Extra(wide);
  const shown = large ? MAX_32 : size;
  return concatBytes(
    u32(0x0201_4b50),
    u16(VERSION_ZIP64, VERSION_ZIP64, FLAGS, 0, ...dosTime(modified)),
    u32(crc, shown, shown),
    u16(name.length, extra.length, 0, 0, 0),
    u32(0, far ? MAX_32 : offset),
    name,
    extra,
  );
}

function endOfDirectory(count: number, size: number, offset: number): Bytes {
  const far = offset >= MAX_32;
  const zip64 = concatBytes(
    u32(0x0606_4b50),
    u64(44),
    u16(VERSION_ZIP64, VERSION_ZIP64),
    u32(0, 0),
    u64(count, count, size, offset),
    u32(0x0706_4b50, 0),
    u64(offset + size),
    u32(1),
  );
  return concatBytes(
    far ? zip64 : new Uint8Array(0),
    u32(0x0605_4b50),
    u16(0, 0, count, count),
    u32(size, far ? MAX_32 : offset),
    u16(0),
  );
}

function zip64Extra(values: readonly number[]): Bytes {
  return concatBytes(u16(ZIP64_EXTRA, values.length * 8), u64(...values));
}

/** Local time in steps of two seconds, from 1980 on: `[time, date]`. */
function dosTime(date: Date): [number, number] {
  const year = date.getFullYear();
  if (!(year >= 1980 && year <= 2107)) {
    return [0, (1 << 5) | 1];
  }
  const time = (date.getHours() << 11) | (date.getMinutes() << 5) | (date.getSeconds() >> 1);
  return [time, ((year - 1980) << 9) | ((date.getMonth() + 1) << 5) | date.getDate()];
}

/** Little-endian, unlike the wire protocol. */
function u16(...values: readonly number[]): Bytes {
  const out = new Uint8Array(values.length * 2);
  const view = new DataView(out.buffer);
  values.forEach((value, i) => {
    view.setUint16(i * 2, value, true);
  });
  return out;
}

function u32(...values: readonly number[]): Bytes {
  const out = new Uint8Array(values.length * 4);
  const view = new DataView(out.buffer);
  values.forEach((value, i) => {
    view.setUint32(i * 4, value, true);
  });
  return out;
}

function u64(...values: readonly number[]): Bytes {
  const out = new Uint8Array(values.length * 8);
  const view = new DataView(out.buffer);
  values.forEach((value, i) => {
    view.setBigUint64(i * 8, BigInt(value), true);
  });
  return out;
}
