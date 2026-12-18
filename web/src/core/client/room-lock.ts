// One room at a time in the whole browser, whichever tab it is open in.

/** Lets this browser open a room again. */
export type Release = () => void;

/** `null` if another tab has a room open. Freed by the browser if the tab goes away. */
export function lockRoom(locks: LockManager = navigator.locks): Promise<Release | null> {
  return new Promise((resolve, reject) => {
    locks
      .request('qqs-room', { ifAvailable: true }, (lock) => {
        if (lock === null) {
          resolve(null);
          return undefined;
        }
        // Held until this promise resolves.
        return new Promise<void>((release) => {
          resolve(release);
        });
      })
      .catch(reject);
  });
}
