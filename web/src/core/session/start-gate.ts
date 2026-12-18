// Decides when a file's broadcast starts (docs/design/09-api-and-data-flow.md
// §6.2). Whoever accepts before it starts shares one upload; whoever accepts
// later needs resends, so it pays to wait a little for the others.

import type { TargetState } from '../transfer/sender';

export interface StartGateOptions {
  /** How long to wait for the others after the first accept. */
  waitMs: number;
  /** Called once. */
  start(): void;
  /** Somebody accepted and others have not answered: the wait begins. */
  onWaiting(): void;
}

export class StartGate {
  private timer: ReturnType<typeof setTimeout> | undefined;
  private skipped = false;
  private closed = false;
  private states: readonly TargetState[] = [];

  constructor(private readonly options: StartGateOptions) {}

  /** The targets' states changed. */
  update(states: readonly TargetState[]): void {
    this.states = states;
    if (this.closed || !states.includes('receiving')) {
      return;
    }
    if (this.skipped || !states.includes('pending')) {
      this.open();
    } else if (this.timer === undefined) {
      this.timer = setTimeout(() => {
        this.skip();
      }, this.options.waitMs);
      this.options.onWaiting();
    }
  }

  /** Do not wait for the others; without any accept yet, start at the first one. */
  skip(): void {
    this.skipped = true;
    this.update(this.states);
  }

  /** Never start (any more). */
  close(): void {
    this.closed = true;
    clearTimeout(this.timer);
  }

  private open(): void {
    this.close();
    this.options.start();
  }
}
