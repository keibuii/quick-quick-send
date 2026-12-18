// Client-side timings of the transfer protocol (docs/design/09-api-and-data-flow.md
// §6.2 and §6.4). Relay limits never live here: they come from ROOM_JOINED.

export interface ReceiverTuning {
  /** Send a CHUNK_ACK after this many new chunks... */
  ackEveryChunks: number;
  /** ...or this long after the first unacknowledged chunk. */
  ackDelayMs: number;
  /**
   * After FILE_DONE, wait this long without chunks before asking for missing
   * ones: FILE_DONE travels on the control path and may overtake the last chunks.
   */
  quietAfterDoneMs: number;
  /** Without FILE_DONE, ask for holes after this long without a chunk (lagging or lost). */
  stallMs: number;
  /** Chunks that arrive before KEY_WRAP are held up to this many bytes, then dropped. */
  pendingMaxBytes: number;
}

export const RECEIVER_TUNING: ReceiverTuning = {
  ackEveryChunks: 16,
  ackDelayMs: 200,
  quietAfterDoneMs: 500,
  stallMs: 3000,
  pendingMaxBytes: 4 * 1024 * 1024,
};

/** Resent chunks sent between two live chunks, so resends never starve the broadcast. */
export const RESENDS_PER_LIVE_CHUNK = 2;

/** After the first accept, wait this long for the other targets before broadcasting. */
export const ACCEPT_WAIT_MS = 30_000;
