const WINDOW_MS = 5000;
/** Too little to go on: a first guess would jump around. */
const MIN_SPAN_MS = 1000;

/** Speed over the last few seconds, for "time left". */
export class RateMeter {
  private samples: { at: number; bytes: number }[] = [];

  add(bytes: number, now: number): void {
    const last = this.samples.at(-1);
    if (last !== undefined && bytes < last.bytes) {
      this.samples = [];
    }
    this.samples.push({ at: now, bytes });
    while ((this.samples[1]?.at ?? now) <= now - WINDOW_MS) {
      this.samples.shift();
    }
  }

  /** Seconds until `total`, or `null` while unknown. */
  secondsTo(total: number): number | null {
    const first = this.samples[0];
    const last = this.samples.at(-1);
    if (first === undefined || last === undefined || last.at - first.at < MIN_SPAN_MS) {
      return null;
    }
    const perSecond = ((last.bytes - first.bytes) / (last.at - first.at)) * 1000;
    return perSecond > 0 ? Math.max(0, Math.ceil((total - last.bytes) / perSecond)) : null;
  }
}
