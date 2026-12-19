import type { FileInfo } from '../../core/session';

/** What a photo library takes. */
export function isMedia({ mime }: Pick<FileInfo, 'mime'>): boolean {
  return mime.startsWith('image/') || mime.startsWith('video/');
}
