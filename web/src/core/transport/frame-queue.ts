// Received frames waiting for the consumer of `Transport.frames()`.

import type { Bytes } from '../../lib/bytes';

export class FrameQueue {
  private readonly items: Bytes[] = [];
  private waiting: ((value: IteratorResult<Bytes>) => void) | null = null;
  private ended = false;

  push(frame: Bytes): void {
    if (this.waiting !== null) {
      this.waiting({ value: frame, done: false });
      this.waiting = null;
    } else if (!this.ended) {
      this.items.push(frame);
    }
  }

  /** Frames already queued are still delivered, then iteration stops. */
  end(): void {
    this.ended = true;
    this.waiting?.({ value: undefined, done: true });
    this.waiting = null;
  }

  [Symbol.asyncIterator](): AsyncIterator<Bytes> {
    return {
      next: () => {
        const item = this.items.shift();
        if (item !== undefined) {
          return Promise.resolve({ value: item, done: false });
        }
        if (this.ended) {
          return Promise.resolve({ value: undefined, done: true });
        }
        return new Promise((resolve) => {
          this.waiting = resolve;
        });
      },
    };
  }
}
