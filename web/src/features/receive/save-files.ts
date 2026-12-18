// Hands received files to the device. No browser offers one way that works
// everywhere: iPhones need the share sheet to reach the photo library,
// everything else downloads into its usual folder.

const KEEP_URL_MS = 60_000;
/** Browsers drop downloads that start all at once. */
const DOWNLOAD_GAP_MS = 300;

export interface SaveEnvironment {
  /** iPhone or iPad. */
  shareFirst: boolean;
}

/** `false` if the user closed the share sheet. */
export async function saveFiles(
  files: readonly File[],
  { shareFirst }: SaveEnvironment,
): Promise<boolean> {
  if (shareFirst) {
    const shared = await share([...files]);
    if (shared !== 'unavailable') {
      return shared === 'shared';
    }
  }
  for (const file of files) {
    download(file);
    await new Promise((resolve) => setTimeout(resolve, DOWNLOAD_GAP_MS));
  }
  return true;
}

async function share(files: File[]): Promise<'shared' | 'closed' | 'unavailable'> {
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

function download(file: File): void {
  const url = URL.createObjectURL(file);
  const link = document.createElement('a');
  link.href = url;
  link.download = file.name;
  link.click();
  // The download reads from the URL after `click` returns.
  setTimeout(() => {
    URL.revokeObjectURL(url);
  }, KEEP_URL_MS);
}
