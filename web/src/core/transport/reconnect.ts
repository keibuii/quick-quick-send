// Keeps a session connected: connect, hand the transport to the session
// (HELLO, JOIN_ROOM with session_token, RESUME_REQUEST), wait for it to
// drop, back off, try again (docs/design/09-api-and-data-flow.md §7).

import type { Result } from '../../lib/result';
import { backoffDelay } from './backoff';
import { keepAlive, type KeepaliveOptions } from './keepalive';
import type { CloseInfo, Transport } from './transport';

export type ConnectionState = 'connecting' | 'connected' | 'waiting' | 'stopped';

/** What the session decides after its handshake on a fresh connection. */
export type Verdict = 'keep' | 'stop';

export interface ConnectionHandlers {
  /** Runs the handshake; `stop` ends the loop (room closed, kicked, invite used). */
  onConnected(transport: Transport): Promise<Verdict>;
  onStateChange?(state: ConnectionState, detail?: { retryInMs?: number; close?: CloseInfo }): void;
}

export interface ReconnectOptions {
  /** A connection that lived this long resets the backoff. */
  stableAfterMs: number;
  keepalive: Partial<KeepaliveOptions>;
  random: () => number;
  now: () => number;
}

const DEFAULTS: ReconnectOptions = {
  stableAfterMs: 10_000,
  keepalive: {},
  random: Math.random,
  now: () => Date.now(),
};

/** Resolves once `signal` aborts or the session says `stop`. */
export async function maintainConnection(
  connect: () => Promise<Result<Transport, unknown>>,
  handlers: ConnectionHandlers,
  signal: AbortSignal,
  options: Partial<ReconnectOptions> = {},
): Promise<void> {
  const settings = { ...DEFAULTS, ...options };
  const aborted = () => signal.aborted;
  let attempt = 0;
  while (!aborted()) {
    handlers.onStateChange?.('connecting');
    const connected = await connect();
    if (connected.ok) {
      const startedAt = settings.now();
      const verdict = await serve(connected.value, handlers, signal, settings.keepalive);
      if (verdict === 'stop') {
        break;
      }
      attempt = settings.now() - startedAt >= settings.stableAfterMs ? 0 : attempt;
    }
    if (aborted()) {
      break;
    }
    const retryInMs = backoffDelay(attempt, settings.random);
    attempt += 1;
    handlers.onStateChange?.('waiting', { retryInMs });
    await sleep(retryInMs, signal);
  }
  handlers.onStateChange?.('stopped');
}

async function serve(
  transport: Transport,
  handlers: ConnectionHandlers,
  signal: AbortSignal,
  keepalive: Partial<KeepaliveOptions>,
): Promise<Verdict> {
  const onAbort = () => {
    transport.close();
  };
  signal.addEventListener('abort', onAbort, { once: true });
  keepAlive(transport, keepalive);
  try {
    const verdict = await handlers.onConnected(transport).catch((): Verdict => 'keep');
    if (verdict === 'stop') {
      transport.close();
      return 'stop';
    }
    handlers.onStateChange?.('connected');
    const close = await transport.closed;
    handlers.onStateChange?.('waiting', { close });
    return 'keep';
  } finally {
    signal.removeEventListener('abort', onAbort);
  }
}

function sleep(ms: number, signal: AbortSignal): Promise<void> {
  return new Promise((resolve) => {
    const timer = setTimeout(done, ms);
    function done() {
      clearTimeout(timer);
      signal.removeEventListener('abort', done);
      resolve();
    }
    signal.addEventListener('abort', done, { once: true });
  });
}
