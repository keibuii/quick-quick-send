import { describe, expect, it } from 'vitest';

import { RateMeter } from './rate-meter';

describe('RateMeter', () => {
  it('says nothing until it has seen a second of progress', () => {
    const meter = new RateMeter();
    meter.add(0, 0);
    meter.add(500, 500);
    expect(meter.secondsTo(1000)).toBeNull();
  });

  it('estimates from the last few seconds only', () => {
    const meter = new RateMeter();
    meter.add(0, 0);
    for (let second = 10; second <= 16; second += 1) {
      meter.add((second - 10) * 100, second * 1000);
    }
    expect(meter.secondsTo(1000)).toBe(4);
  });

  it('does not promise an end while nothing moves', () => {
    const meter = new RateMeter();
    meter.add(100, 0);
    meter.add(100, 2000);
    expect(meter.secondsTo(1000)).toBeNull();
  });

  it('starts over when the count goes back', () => {
    const meter = new RateMeter();
    meter.add(900, 0);
    meter.add(10, 2000);
    expect(meter.secondsTo(1000)).toBeNull();
  });
});
