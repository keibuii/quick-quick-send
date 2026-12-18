// Chunks targets asked for again (RESUME_REQUEST), served round-robin so one
// target far behind cannot starve the others.

import { rangeIndices, type ChunkRange } from './bitmap';

export class ResendQueue {
  private readonly pending = new Map<number, Set<number>>();
  /** Targets that asked since their last FILE_DONE, even with nothing missing. */
  private readonly askedDone = new Set<number>();
  private turn = 0;

  constructor(private readonly totalChunks: number) {}

  add(peerId: number, missing: readonly ChunkRange[]): void {
    const set = this.pending.get(peerId) ?? new Set<number>();
    for (const index of rangeIndices(missing, this.totalChunks)) {
      set.add(index);
    }
    this.pending.set(peerId, set);
    this.askedDone.add(peerId);
  }

  remove(peerId: number): void {
    this.pending.delete(peerId);
    this.askedDone.delete(peerId);
  }

  /** Nobody waits for a chunk, nor for the FILE_DONE that follows. */
  get isEmpty(): boolean {
    return this.askedDone.size === 0;
  }

  /** The next chunk to resend, lowest index first within a target. */
  next(): { peerId: number; index: number } | null {
    const peers = [...this.pending.keys()];
    for (let tried = 0; tried < peers.length; tried += 1) {
      const peerId = peers[(this.turn + tried) % peers.length] ?? 0;
      const set = this.pending.get(peerId);
      if (set !== undefined && set.size > 0) {
        const index = Math.min(...set);
        set.delete(index);
        this.turn = (this.turn + tried + 1) % peers.length;
        return { peerId, index };
      }
    }
    return null;
  }

  /** Targets whose requested chunks are all sent: they get FILE_DONE again. */
  takeDrained(): number[] {
    const drained = [...this.askedDone].filter((peerId) => this.pending.get(peerId)?.size === 0);
    for (const peerId of drained) {
      this.remove(peerId);
    }
    return drained;
  }
}
