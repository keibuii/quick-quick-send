/**
 * Runs `task` at most once per `intervalMs`, however often it is requested,
 * and always once more after the last request (e.g. saving a bitmap while
 * chunks arrive).
 */
export class Coalescer {
  private timer: ReturnType<typeof setTimeout> | undefined;
  private requested = false;

  constructor(
    private readonly intervalMs: number,
    private readonly task: () => Promise<void>,
  ) {}

  request(): void {
    this.requested = true;
    this.timer ??= setTimeout(() => void this.run(), this.intervalMs);
  }

  /** Runs a pending task now (e.g. before closing). */
  async flush(): Promise<void> {
    clearTimeout(this.timer);
    this.timer = undefined;
    if (this.requested) {
      this.requested = false;
      await this.task();
    }
  }

  private async run(): Promise<void> {
    this.timer = undefined;
    await this.flush();
  }
}
