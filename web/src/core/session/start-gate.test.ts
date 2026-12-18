import { afterEach, beforeEach, expect, it, vi } from 'vitest';

import { StartGate } from './start-gate';

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

function gate() {
  const start = vi.fn();
  const onWaiting = vi.fn();
  return { start, onWaiting, gate: new StartGate({ waitMs: 30_000, start, onWaiting }) };
}

it('starts at once when every target has answered', () => {
  const g = gate();
  g.gate.update(['receiving', 'rejected', 'gone']);
  expect(g.start).toHaveBeenCalledOnce();
  expect(g.onWaiting).not.toHaveBeenCalled();
});

it('waits from the first accept, then starts without the silent ones', () => {
  const g = gate();
  g.gate.update(['pending', 'pending', 'pending']);
  vi.advanceTimersByTime(60_000);
  expect(g.onWaiting).not.toHaveBeenCalled();

  g.gate.update(['receiving', 'pending', 'pending']);
  vi.advanceTimersByTime(20_000);
  // A second accept does not prolong the wait.
  g.gate.update(['receiving', 'receiving', 'pending']);
  vi.advanceTimersByTime(9_999);
  expect(g.start).not.toHaveBeenCalled();
  vi.advanceTimersByTime(1);
  expect(g.start).toHaveBeenCalledOnce();
  expect(g.onWaiting).toHaveBeenCalledOnce();
});

it('starts early when the last one answers, and only once', () => {
  const g = gate();
  g.gate.update(['receiving', 'pending']);
  g.gate.update(['receiving', 'rejected']);
  g.gate.update(['verified', 'rejected']);
  vi.advanceTimersByTime(60_000);
  expect(g.start).toHaveBeenCalledOnce();
});

it('skips the wait on request, even before anyone accepted', () => {
  const waiting = gate();
  waiting.gate.update(['receiving', 'pending']);
  waiting.gate.skip();
  expect(waiting.start).toHaveBeenCalledOnce();

  const early = gate();
  early.gate.skip();
  early.gate.update(['pending', 'pending']);
  expect(early.start).not.toHaveBeenCalled();
  early.gate.update(['receiving', 'pending']);
  expect(early.start).toHaveBeenCalledOnce();
});

it('never starts once closed', () => {
  const g = gate();
  g.gate.update(['receiving', 'pending']);
  g.gate.close();
  vi.advanceTimersByTime(60_000);
  g.gate.skip();
  expect(g.start).not.toHaveBeenCalled();
});
