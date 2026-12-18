// Lets a loop sleep until an event handler has new work for it.

export class Wakeup {
  private resolve: (() => void) | null = null;

  /** Resolves on the next `notify()` or when `signal` aborts. */
  wait(signal: AbortSignal): Promise<void> {
    return new Promise((resolve) => {
      if (signal.aborted) {
        resolve();
        return;
      }
      this.resolve = resolve;
      signal.addEventListener(
        'abort',
        () => {
          resolve();
        },
        { once: true },
      );
    });
  }

  notify(): void {
    this.resolve?.();
    this.resolve = null;
  }
}
