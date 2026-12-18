// PING on a quiet connection, and close it when nothing arrives for too long:
// a phone switching Wi-Fi ↔ 4G often leaves a socket that never reports close.

import { encodeFrame, encodeMessage } from '../protocol';
import type { Transport } from './transport';

export interface KeepaliveOptions {
  intervalMs: number;
  /** No frame received for this long → the connection is dead. */
  timeoutMs: number;
  now: () => number;
}

const DEFAULTS: KeepaliveOptions = { intervalMs: 15_000, timeoutMs: 45_000, now: () => Date.now() };

/** Code the client uses when it drops a connection that went silent. */
export const CLOSE_SILENT = 4000;

/** Runs until the transport closes. */
export function keepAlive(transport: Transport, options: Partial<KeepaliveOptions> = {}): void {
  const { intervalMs, timeoutMs, now } = { ...DEFAULTS, ...options };
  const timer = setInterval(() => {
    const silence = now() - transport.lastReceivedAt;
    if (silence >= timeoutMs) {
      transport.close(CLOSE_SILENT, 'no traffic');
    } else if (silence >= intervalMs) {
      const ping = encodeMessage(0, { type: 'PING', body: { ts: now() } });
      transport.sendControl(encodeFrame(ping)).catch(() => undefined);
    }
  }, intervalMs / 3);
  void transport.closed.then(() => {
    clearInterval(timer);
  });
}
