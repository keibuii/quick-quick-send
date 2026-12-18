import { useEffect, useState } from 'react';

import { t } from '../../lib/i18n';
import { RateMeter } from '../../lib/rate-meter';
import type { Progress } from './progress';

/** "20 giây" until everything is there; `null` while unknown or finished. */
export function useTimeLeft({ bytes, bytesDone }: Progress): string | null {
  const [meter] = useState(() => new RateMeter());
  const [seconds, setSeconds] = useState<number | null>(null);
  useEffect(() => {
    meter.add(bytesDone, Date.now());
    setSeconds(meter.secondsTo(bytes));
  }, [meter, bytes, bytesDone]);
  if (seconds === null || bytesDone >= bytes) {
    return null;
  }
  return seconds < 60
    ? t('room.seconds', { count: Math.max(1, seconds) })
    : t('room.minutes', { count: Math.ceil(seconds / 60) });
}
