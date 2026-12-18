// Groups received chunk indices into one CHUNK_ACK per few chunks or per
// short delay, whichever comes first.

import { toRanges, type ChunkRange } from './bitmap';
import type { ReceiverTuning } from './tuning';

export class AckBatcher {
  private indices: number[] = [];
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor(
    private readonly tuning: Pick<ReceiverTuning, 'ackEveryChunks' | 'ackDelayMs'>,
    private readonly send: (ranges: ChunkRange[]) => void,
  ) {}

  add(index: number): void {
    this.indices.push(index);
    if (this.indices.length >= this.tuning.ackEveryChunks) {
      this.flush();
    } else {
      this.timer ??= setTimeout(() => {
        this.flush();
      }, this.tuning.ackDelayMs);
    }
  }

  flush(): void {
    clearTimeout(this.timer);
    this.timer = undefined;
    if (this.indices.length > 0) {
      this.send(toRanges(this.indices));
      this.indices = [];
    }
  }

  dispose(): void {
    clearTimeout(this.timer);
    this.timer = undefined;
    this.indices = [];
  }
}
