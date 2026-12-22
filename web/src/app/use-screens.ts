import { useEffect, useState } from 'react';

/**
 * Screens outside a room, as a stack that follows the browser's Back button.
 * They have no URLs of their own: only room links do.
 */
export function useScreens<Screen>(first: Screen) {
  const [stack, setStack] = useState<readonly Screen[]>([first]);
  useEffect(() => {
    const onPopState = () => {
      setStack((screens) => (screens.length > 1 ? screens.slice(0, -1) : screens));
    };
    window.addEventListener('popstate', onPopState);
    return () => {
      window.removeEventListener('popstate', onPopState);
    };
  }, []);
  return {
    screen: stack.at(-1) ?? first,
    open: (screen: Screen) => {
      history.pushState(null, '');
      setStack((screens) => [...screens, screen]);
    },
    /** Takes the current screen's place, so that Back does not return to it. */
    replace: (screen: Screen) => {
      setStack((screens) => [...screens.slice(0, -1), screen]);
    },
    back: () => {
      history.back();
    },
    /** Starts over, as after a room. */
    reset: (screen: Screen) => {
      setStack([screen]);
    },
  };
}
