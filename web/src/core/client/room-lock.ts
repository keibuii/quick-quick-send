// One tab per room: two tabs would keep taking the connection from each other.

/** Frees the room for other tabs. */
export type Release = () => void;

/** `null` if another tab has the room. Freed by the browser if the tab goes away. */
export function lockRoom(
  roomCode: string,
  locks: LockManager = navigator.locks,
): Promise<Release | null> {
  return new Promise((resolve, reject) => {
    locks
      .request(`qqs-room-${roomCode}`, { ifAvailable: true }, (lock) => {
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
