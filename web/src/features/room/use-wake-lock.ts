import { useEffect } from 'react';

/**
 * Keeps the screen on while `active`. Browsers drop the lock whenever the page
 * is hidden, so it is requested again on return. Not supported or refused (low
 * battery): the note on screen still asks the user to keep it on.
 */
export function useWakeLock(active: boolean): void {
  useEffect(() => {
    if (!active || !('wakeLock' in navigator)) {
      return undefined;
    }
    let held: WakeLockSentinel | null = null;
    let stopped = false;
    const request = async () => {
      if (document.visibilityState !== 'visible') {
        return;
      }
      const lock = await navigator.wakeLock.request('screen').catch(() => null);
      if (stopped) {
        await lock?.release();
      } else {
        held = lock;
      }
    };
    const onVisibilityChange = () => void request();
    void request();
    document.addEventListener('visibilitychange', onVisibilityChange);
    return () => {
      stopped = true;
      document.removeEventListener('visibilitychange', onVisibilityChange);
      void held?.release();
    };
  }, [active]);
}
