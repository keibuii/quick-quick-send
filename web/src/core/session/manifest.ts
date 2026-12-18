// The MANIFEST contents (docs/design/09-api-and-data-flow.md §5): file names
// and types, only ever sent encrypted. The sender is another person's device,
// so everything in it is checked before use.

import * as v from 'valibot';

import { utf8, type Bytes } from '../../lib/bytes';
import { err, ok, type Result } from '../../lib/result';
import { openManifest, sealManifest, type Direction } from '../crypto';
import { parseFileId, type FileId } from '../protocol';
import { chunkCount } from '../transfer/chunker';
import type { FileInfo } from './file-events';

/** Keeps a manifest with names and types of maximum length inside one control frame. */
export const MANIFEST_MAX_FILES = 50;
const NAME_MAX = 255;
const MIME_MAX = 127;

const nonNegative = v.pipe(v.number(), v.safeInteger(), v.minValue(0));

const entrySchema = v.pipe(
  v.object({
    file_id: v.pipe(
      v.string(),
      v.check((s) => parseFileId(s) !== null, 'bad file_id'),
      v.transform((s) => s as FileId),
    ),
    name: v.pipe(v.string(), v.transform(safeFileName)),
    size: nonNegative,
    mime: v.pipe(v.string(), v.maxLength(MIME_MAX)),
    last_modified: v.pipe(v.number(), v.safeInteger()),
    chunk_size: v.pipe(nonNegative, v.minValue(1)),
    total_chunks: nonNegative,
  }),
  v.check((f) => f.total_chunks === chunkCount(f.size, f.chunk_size), 'bad total_chunks'),
);

const manifestSchema = v.object({ files: v.array(entrySchema) });

export type ManifestEntry = v.InferOutput<typeof entrySchema>;

/** A name safe to save under: no path, no control or bidi characters, bounded length. */
export function safeFileName(name: string): string {
  const cleaned = name
    // eslint-disable-next-line no-control-regex -- control characters are what is removed
    .replace(/[\u0000-\u001f\u007f\u200e\u200f\u202a-\u202e\u2066-\u2069]/g, '')
    .replace(/[/\\]/g, '_')
    .trim();
  const bounded = shorten(cleaned);
  return bounded === '' || bounded === '.' || bounded === '..' ? 'file' : bounded;
}

/** Cuts the middle out of a long name, so the extension stays. */
function shorten(name: string): string {
  if (name.length <= NAME_MAX) {
    return name;
  }
  const dot = name.lastIndexOf('.');
  const extension = dot > 0 && name.length - dot <= 16 ? name.slice(dot) : '';
  return name.slice(0, NAME_MAX - extension.length) + extension;
}

/** MIME types come from the browser; an odd one is dropped, not sent. */
export function safeMime(mime: string): string {
  return mime.length <= MIME_MAX ? mime : '';
}

export function sealFiles(
  pairKey: CryptoKey,
  direction: Direction,
  files: readonly ManifestEntry[],
): Promise<Bytes> {
  return sealManifest(pairKey, direction, utf8(JSON.stringify({ files })));
}

export async function openFiles(
  pairKey: CryptoKey,
  direction: Direction,
  sealed: Bytes,
): Promise<Result<ManifestEntry[], 'auth_failed' | 'invalid'>> {
  const opened = await openManifest(pairKey, direction, sealed);
  if (!opened.ok) {
    return opened;
  }
  try {
    const json: unknown = JSON.parse(
      new TextDecoder('utf-8', { fatal: true }).decode(opened.value),
    );
    const parsed = v.safeParse(manifestSchema, json);
    return parsed.success ? ok(parsed.output.files) : err('invalid');
  } catch {
    return err('invalid');
  }
}

export function fileInfo(entry: Omit<ManifestEntry, 'chunk_size'>): FileInfo {
  return {
    fileId: entry.file_id,
    name: entry.name,
    size: entry.size,
    mime: entry.mime,
    lastModified: entry.last_modified,
    totalChunks: entry.total_chunks,
  };
}
