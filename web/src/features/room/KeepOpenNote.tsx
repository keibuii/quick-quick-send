import { useEffect, useState } from 'react';

import { isMobile } from '../../lib/device';
import { t, type MessageKey } from '../../lib/i18n';
import { Note } from '../../ui/layout';
import { useWakeLock } from './use-wake-lock';

const RESUMED_SHOWN_MS = 6000;

interface KeepOpenNoteProps {
  activity: 'sending' | 'receiving';
  keepAwake: boolean;
}

/**
 * Stays on screen as long as files move: a phone pauses the app as soon as the
 * user switches away, and from the host that stops the whole room.
 */
export function KeepOpenNote({ activity, keepAwake }: KeepOpenNoteProps) {
  useWakeLock(keepAwake);
  const mobile = isMobile(navigator);
  const resumed = useJustResumed(mobile);
  const key: MessageKey = resumed
    ? 'keepOpen.resumed'
    : `keepOpen.${activity}${mobile ? '' : 'Desktop'}`;
  return <Note icon={mobile ? 'phone' : 'alert'}>{t(key)}</Note>;
}

/** True for a moment after the user comes back to the page. */
function useJustResumed(enabled: boolean): boolean {
  const [resumed, setResumed] = useState(false);
  useEffect(() => {
    if (!enabled) {
      return undefined;
    }
    let timer: ReturnType<typeof setTimeout> | undefined;
    const onVisibilityChange = () => {
      clearTimeout(timer);
      setResumed(document.visibilityState === 'visible');
      timer = setTimeout(() => {
        setResumed(false);
      }, RESUMED_SHOWN_MS);
    };
    document.addEventListener('visibilitychange', onVisibilityChange);
    return () => {
      clearTimeout(timer);
      document.removeEventListener('visibilitychange', onVisibilityChange);
    };
  }, [enabled]);
  return resumed;
}
