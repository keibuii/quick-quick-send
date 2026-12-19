// Hands received files to the device. Neither way reports whether the file
// really ended up there.

import { isIos } from '../../lib/device';

/** The browser may first ask where to save, and reads from the URL only then. */
const KEEP_URL_MS = 10 * 60_000;

export type Outcome = 'done' | 'closed' | 'failed';

/**
 * iPhones use the share sheet, the only way into their photo library; it takes
 * several files. Elsewhere one file per tap: browsers drop further downloads.
 */
export async function handOver(files: File[]): Promise<Outcome> {
  const shared = isIos(navigator) ? await share(files) : 'failed';
  const [only] = files;
  if (shared !== 'failed' || only === undefined || files.length > 1) {
    return shared;
  }
  download(only);
  return 'done';
}

function download(file: File): void {
  const url = URL.createObjectURL(file);
  const link = document.createElement('a');
  link.href = url;
  link.download = file.name;
  link.click();
  setTimeout(() => {
    URL.revokeObjectURL(url);
  }, KEEP_URL_MS);
}

async function share(files: File[]): Promise<Outcome> {
  if (!('canShare' in navigator) || !navigator.canShare({ files })) {
    return 'failed';
  }
  try {
    await navigator.share({ files });
    return 'done';
  } catch (error) {
    const closed = error instanceof DOMException && error.name === 'AbortError';
    return closed ? 'closed' : 'failed';
  }
}
