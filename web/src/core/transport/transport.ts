// One connection to the relay (docs/design/06-web-client.md §3). WebSocket
// now; WebTransport later behind the same interface (ADR-0009).

import type { Bytes } from '../../lib/bytes';

export interface CloseInfo {
  code: number;
  /** For logs only. */
  reason: string;
  /** Whether this side asked for the close. */
  local: boolean;
}

export interface Transport {
  readonly kind: 'ws' | 'wt';
  /** Control frames go out at once: they are small and must not wait behind data. */
  sendControl(frame: Bytes): Promise<void>;
  /** DATA_CHUNK frames; resolves once the transport has room (backpressure). */
  sendData(frame: Bytes): Promise<void>;
  /** Every received frame in order; ends when the connection closes. Single consumer. */
  frames(): AsyncIterable<Bytes>;
  /** Milliseconds timestamp of the last received frame (for keepalive). */
  readonly lastReceivedAt: number;
  readonly closed: Promise<CloseInfo>;
  close(code?: number, reason?: string): void;
}

/** Sending on a connection that has closed. */
export class TransportClosedError extends Error {
  constructor() {
    super('transport closed');
    this.name = 'TransportClosedError';
  }
}
