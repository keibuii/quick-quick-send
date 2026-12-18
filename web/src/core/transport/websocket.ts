// WebSocket transport: one frame per binary message
// (docs/design/03-wire-protocol.md, transport mapping; 09 §6.3 for backpressure).

import type { Bytes } from '../../lib/bytes';
import { err, ok, type Result } from '../../lib/result';
import { FrameQueue } from './frame-queue';
import { TransportClosedError, type CloseInfo, type Transport } from './transport';

export const WS_SUBPROTOCOL = 'qqs.v1';
/** Close code for a connection the client gave up on (keepalive, user). */
export const CLOSE_NORMAL = 1000;

export interface WebSocketOptions {
  /** `sendData` waits while this many bytes are still buffered. */
  highWaterMark: number;
  pollMs: number;
  connectTimeoutMs: number;
  /** For tests. */
  WebSocket: new (url: string, protocols: string) => WebSocket;
  now: () => number;
}

const DEFAULTS: WebSocketOptions = {
  highWaterMark: 4 * 1024 * 1024,
  pollMs: 15,
  connectTimeoutMs: 10_000,
  WebSocket: globalThis.WebSocket,
  now: () => Date.now(),
};

export type ConnectError = 'unreachable' | 'timeout';

export function connectWebSocket(
  url: string,
  options: Partial<WebSocketOptions> = {},
): Promise<Result<Transport, ConnectError>> {
  const settings = { ...DEFAULTS, ...options };
  const socket = new settings.WebSocket(url, WS_SUBPROTOCOL);
  socket.binaryType = 'arraybuffer';
  return new Promise((resolve) => {
    const timer = setTimeout(() => {
      resolve(err('timeout'));
      socket.close();
    }, settings.connectTimeoutMs);
    socket.onopen = () => {
      clearTimeout(timer);
      resolve(ok(new WebSocketConn(socket, settings)));
    };
    socket.onclose = () => {
      clearTimeout(timer);
      resolve(err('unreachable'));
    };
  });
}

class WebSocketConn implements Transport {
  readonly kind = 'ws';
  readonly closed: Promise<CloseInfo>;
  lastReceivedAt: number;
  private readonly queue = new FrameQueue();
  private closedLocally = false;
  private isClosed = false;

  constructor(
    private readonly socket: WebSocket,
    private readonly settings: WebSocketOptions,
  ) {
    this.lastReceivedAt = settings.now();
    socket.onmessage = (event: MessageEvent<unknown>) => {
      if (event.data instanceof ArrayBuffer) {
        this.lastReceivedAt = settings.now();
        this.queue.push(new Uint8Array(event.data));
      }
    };
    this.closed = new Promise((resolve) => {
      socket.onclose = (event) => {
        this.isClosed = true;
        this.queue.end();
        resolve({ code: event.code, reason: event.reason, local: this.closedLocally });
      };
    });
  }

  sendControl(frame: Bytes): Promise<void> {
    if (this.isClosed || this.socket.readyState !== this.socket.OPEN) {
      return Promise.reject(new TransportClosedError());
    }
    this.socket.send(frame);
    return Promise.resolve();
  }

  async sendData(frame: Bytes): Promise<void> {
    // The browser cannot push back on send(): poll its buffer instead.
    while (!this.isClosed && this.socket.bufferedAmount >= this.settings.highWaterMark) {
      await new Promise((resolve) => setTimeout(resolve, this.settings.pollMs));
    }
    await this.sendControl(frame);
  }

  frames(): AsyncIterable<Bytes> {
    return this.queue;
  }

  close(code = CLOSE_NORMAL, reason = ''): void {
    this.closedLocally = true;
    this.socket.close(code, reason);
  }
}
