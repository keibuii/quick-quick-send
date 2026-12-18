import { t } from '../../lib/i18n';

/** Where the system has a share sheet (phones, some computers). */
export function canShareLinks(): boolean {
  return 'share' in navigator;
}

/** Resolves to `false` if nothing was shared, so the caller can copy instead. */
export async function shareLink(url: string): Promise<boolean> {
  try {
    await navigator.share({ title: t('app.title'), text: t('invite.shareText'), url });
    return true;
  } catch (error) {
    // Closing the share sheet is a choice, not a failure.
    return error instanceof DOMException && error.name === 'AbortError';
  }
}
