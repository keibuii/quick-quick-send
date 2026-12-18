const UNITS = ['B', 'KB', 'MB', 'GB', 'TB'] as const;
const STEP = 1024;

const number = new Intl.NumberFormat('vi-VN', { maximumFractionDigits: 1 });

/**
 * A byte count for people: powers of 1024 (relay limits are set in KiB / MiB /
 * GiB), labelled the way phones and file managers label them.
 */
export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) {
    throw new RangeError(`not a byte count: ${String(bytes)}`);
  }
  let value = bytes;
  let unit = 0;
  while (value >= STEP && unit < UNITS.length - 1) {
    value /= STEP;
    unit += 1;
  }
  return `${number.format(value)} ${UNITS[unit] ?? 'B'}`;
}
