// Reconnect delays: 0.5 s doubling to 8 s (docs/design/06-web-client.md §3),
// with jitter so phones that lost the same Wi-Fi do not retry in lockstep.

const FIRST_MS = 500;
const MAX_MS = 8000;

/** Delay before attempt `attempt` (0 = first retry); between 50% and 100% of the step. */
export function backoffDelay(attempt: number, random: () => number = Math.random): number {
  const step = Math.min(MAX_MS, FIRST_MS * 2 ** Math.max(0, attempt));
  return Math.round(step * (0.5 + random() / 2));
}
