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

const manifestSchema = v.object({
  files: v.pipe(v.array(entrySchema), v.maxLength(MANIFEST_MAX_FILES)),
});

export type ManifestEntry = v.InferOutput<typeof entrySchema>;

/**
 * A name safe to save under: no path; no control, format (invisible or
 * reordering) or line separator characters; bounded length.
 */
export function safeFileName(name: string): string {
  const cleaned = name
    .replace(/[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/gu, '')
    .replace(/[/\\]/g, '_')
    .trim();
  const bounded = shorten(cleaned);
  return bounded === '' || bounded === '.' || bounded === '..' ? 'file' : bounded;
}

/** Cuts the end of a long name's stem, so the extension stays; never splits a character. */
function shorten(name: string): string {
  const chars = Array.from(name);
  if (chars.length <= NAME_MAX) {
    return name;
  }
  const dot = chars.lastIndexOf('.');
  const extension = dot > 0 && chars.length - dot <= 16 ? chars.slice(dot) : [];
  return [...chars.slice(0, NAME_MAX - extension.length), ...extension].join('');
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
