import { useEffect } from 'react';

/**
 * While `active`, pulling the page down does not reload it. One CSS property
 * is enough for Android; Safari ignores it for this gesture (WebKit bug
 * 275947), so there the touch itself is stopped.
 */
export function useNoPullToRefresh(active: boolean): void {
  useEffect(() => {
    if (!active) {
      return undefined;
    }
    const { style } = document.documentElement;
    style.overscrollBehaviorY = 'contain';
    let start: Touch | undefined;
    const onStart = (event: TouchEvent) => {
      start = event.touches[0];
    };
    const onMove = (event: TouchEvent) => {
      const [touch, second] = event.touches;
      if (start === undefined || touch === undefined || second !== undefined) {
        return;
      }
      const down = touch.clientY - start.clientY;
      const sideways = Math.abs(touch.clientX - start.clientX);
      if (down > sideways && event.cancelable && !canScrollUp(event.target)) {
        event.preventDefault();
      }
    };
    document.addEventListener('touchstart', onStart, { passive: true });
    // Browsers assume listeners on the document are passive, which cannot stop a touch.
    document.addEventListener('touchmove', onMove, { passive: false });
    return () => {
      style.overscrollBehaviorY = '';
      document.removeEventListener('touchstart', onStart);
      document.removeEventListener('touchmove', onMove);
    };
  }, [active]);
}

/** Something under the finger, up to the page itself, is scrolled down. */
function canScrollUp(target: EventTarget | null): boolean {
  let element = target instanceof Element ? target : null;
  while (element !== null) {
    if (element.scrollTop > 0) {
      return true;
    }
    element = element.parentElement;
  }
  return false;
}
