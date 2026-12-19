// Hands received files to the browser. Neither way reports whether the file
// really ended up on the device.

/** The browser may first ask where to save, and reads from the URL only then. */
const KEEP_URL_MS = 10 * 60_000;

/** One file per tap: browsers block or drop further downloads. */
export function download(file: File): void {
  const url = URL.createObjectURL(file);
  const link = document.createElement('a');
  link.href = url;
  link.download = file.name;
  link.click();
  setTimeout(() => {
    URL.revokeObjectURL(url);
  }, KEEP_URL_MS);
}

/** The only way into the photo library of an iPhone. Needs a recent tap. */
export async function share(files: File[]): Promise<'shared' | 'closed' | 'unavailable'> {
  if (!('canShare' in navigator) || !navigator.canShare({ files })) {
    return 'unavailable';
  }
  try {
    await navigator.share({ files });
    return 'shared';
  } catch (error) {
    const closed = error instanceof DOMException && error.name === 'AbortError';
    return closed ? 'closed' : 'unavailable';
  }
}
