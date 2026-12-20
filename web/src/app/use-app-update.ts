import { useEffect, useRef, useState } from 'react';
import { useRegisterSW } from 'virtual:pwa-register/react';

import { withoutRooms } from '../core/client';

/** Long enough for a new version to take over; then rooms may open again. */
const TAKE_OVER_MS = 5_000;

/**
 * Switches to a new version while `idle`, never under a running transfer:
 * all tabs change version together, so none of them may have a room open.
 */
export function useAppUpdate(idle: boolean): void {
  const registration = useRef<ServiceWorkerRegistration>(undefined);
  const [replaced, setReplaced] = useState(false);
  const visits = useVisits();
  const {
    needRefresh: [waiting],
    updateServiceWorker,
  } = useRegisterSW({
    onRegisteredSW: (_url, registered) => {
      registration.current = registered;
    },
    onNeedReload: () => {
      setReplaced(true);
    },
  });

  // Browsers look for a new version only when a page loads, and phones keep
  // pages for days.
  useEffect(() => {
    if (visits > 0) {
      registration.current?.update().catch(() => undefined);
    }
  }, [visits]);

  useEffect(() => {
    if (!idle || !waiting) {
      return undefined;
    }
    if (replaced) {
      location.reload();
      return undefined;
    }
    const left = new AbortController();
    const takeOver = async () => {
      await updateServiceWorker();
      await new Promise((resolve) => setTimeout(resolve, TAKE_OVER_MS));
    };
    withoutRooms(takeOver, left.signal).catch(() => undefined);
    return () => {
      left.abort();
    };
  }, [idle, replaced, waiting, updateServiceWorker]);
}

/** How often the user has come back to this page. */
function useVisits(): number {
  const [visits, setVisits] = useState(0);
  useEffect(() => {
    const onChange = () => {
      if (document.visibilityState === 'visible') {
        setVisits((count) => count + 1);
      }
    };
    document.addEventListener('visibilitychange', onChange);
    return () => {
      document.removeEventListener('visibilitychange', onChange);
    };
  }, []);
  return visits;
}
