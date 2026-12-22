// @vitest-environment happy-dom
import { cleanup, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import { useNoPullToRefresh } from './use-no-pull-to-refresh';

function Page({ active }: { active: boolean }) {
  useNoPullToRefresh(active);
  return (
    <div data-testid="list">
      <p>row</p>
    </div>
  );
}

function touch(type: string, points: [x: number, y: number][]): Event {
  const touches = points.map(([clientX, clientY]) => ({ clientX, clientY }));
  return Object.assign(new Event(type, { bubbles: true, cancelable: true }), { touches });
}

/** Whether the page kept the browser from acting on a drag that starts on the row. */
function blocked(dx: number, dy: number, fingers = 1): boolean {
  const row = screen.getByText('row');
  const at = (x: number, y: number) =>
    Array.from({ length: fingers }, (): [number, number] => [x, y]);
  row.dispatchEvent(touch('touchstart', at(100, 100)));
  const move = touch('touchmove', at(100 + dx, 100 + dy));
  row.dispatchEvent(move);
  return move.defaultPrevented;
}

beforeEach(() => {
  document.documentElement.scrollTop = 0;
});

afterEach(cleanup);

describe('useNoPullToRefresh', () => {
  it('stops a pull down from the top of the page', () => {
    render(<Page active />);
    expect(blocked(0, 20)).toBe(true);
    expect(document.documentElement.style.overscrollBehaviorY).toBe('contain');
  });

  it('leaves other gestures alone', () => {
    render(<Page active />);
    expect(blocked(0, -20), 'scrolling down').toBe(false);
    expect(blocked(30, 10), 'swiping sideways').toBe(false);
    expect(blocked(0, 20, 2), 'zooming').toBe(false);
  });

  it('lets a page or a list scroll back up', () => {
    render(<Page active />);
    const list = screen.getByTestId('list');
    list.scrollTop = 50;
    expect(blocked(0, 20)).toBe(false);
    list.scrollTop = 0;
    document.documentElement.scrollTop = 50;
    expect(blocked(0, 20)).toBe(false);
  });

  it('does nothing without a transfer, or once it is over', () => {
    const { rerender } = render(<Page active={false} />);
    expect(blocked(0, 20)).toBe(false);
    rerender(<Page active />);
    rerender(<Page active={false} />);
    expect(blocked(0, 20)).toBe(false);
    expect(document.documentElement.style.overscrollBehaviorY).toBe('');
  });
});
