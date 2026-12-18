// A scriptable stand-in for the browser WebSocket.

import type { Bytes } from '../../lib/bytes';

export class FakeWebSocket {
  static instances: FakeWebSocket[] = [];
  readonly OPEN = 1;
  readonly CLOSED = 3;
  readyState = 0;
  bufferedAmount = 0;
  binaryType = 'blob';
  readonly sent: Bytes[] = [];
  onopen: (() => void) | null = null;
  onmessage: ((event: { data: unknown }) => void) | null = null;
  onclose: ((event: { code: number; reason: string }) => void) | null = null;

  constructor(
    readonly url: string,
    readonly protocols: string,
  ) {
    FakeWebSocket.instances.push(this);
  }

  static latest(): FakeWebSocket {
    const socket = FakeWebSocket.instances.at(-1);
    if (socket === undefined) {
      throw new Error('no socket opened');
    }
    return socket;
  }

  send(data: Bytes): void {
    this.sent.push(data);
  }

  close(code = 1000, reason = ''): void {
    this.serverClose(code, reason);
  }

  // Test controls.
  open(): void {
    this.readyState = this.OPEN;
    this.onopen?.();
  }

  receive(bytes: Uint8Array): void {
    this.onmessage?.({ data: bytes.slice().buffer });
  }

  serverClose(code = 1006, reason = ''): void {
    if (this.readyState !== this.CLOSED) {
      this.readyState = this.CLOSED;
      this.onclose?.({ code, reason });
    }
  }
}

/** The constructor type `connectWebSocket` expects. */
export const fakeWebSocketClass = FakeWebSocket as unknown as new (
  url: string,
  protocols: string,
) => WebSocket;
