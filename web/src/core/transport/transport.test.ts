import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { decodeFrame, decodeMessage, DEFAULT_CONTROL_FRAME_MAX } from '../protocol';
import { backoffDelay } from './backoff';
import { CLOSE_SILENT, keepAlive } from './keepalive';
import { maintainConnection, type ConnectionState } from './reconnect';
import { TransportClosedError, type Transport } from './transport';
import { connectWebSocket, WS_SUBPROTOCOL } from './websocket';
import { FakeWebSocket, fakeWebSocketClass } from './websocket.fixture';

const URL = 'wss://relay.example/v1/ws';
const options = { WebSocket: fakeWebSocketClass, highWaterMark: 100, pollMs: 5 };

beforeEach(() => {
  FakeWebSocket.instances = [];
});

afterEach(() => {
  vi.useRealTimers();
});

async function connected(
  now?: () => number,
): Promise<{ transport: Transport; socket: FakeWebSocket }> {
  const pending = connectWebSocket(URL, now ? { ...options, now } : options);
  const socket = FakeWebSocket.latest();
  socket.open();
  const result = await pending;
  if (!result.ok) {
    throw new Error(result.error);
  }
  return { transport: result.value, socket };
}

describe('connectWebSocket', () => {
  it('opens with the qqs subprotocol and binary frames', async () => {
    const { socket } = await connected();
    expect(socket.protocols).toBe(WS_SUBPROTOCOL);
    expect(socket.binaryType).toBe('arraybuffer');
  });

  it('reports an unreachable relay and a timeout', async () => {
    const refused = connectWebSocket(URL, options);
    FakeWebSocket.latest().serverClose();
    expect(await refused).toEqual({ ok: false, error: 'unreachable' });

    vi.useFakeTimers();
    const slow = connectWebSocket(URL, { ...options, connectTimeoutMs: 50 });
    await vi.advanceTimersByTimeAsync(50);
    expect(await slow).toEqual({ ok: false, error: 'timeout' });
  });
});

describe('WebSocketConn', () => {
  it('yields received frames in order and ends on close', async () => {
    const { transport, socket } = await connected();
    socket.receive(Uint8Array.of(1));
    socket.receive(Uint8Array.of(2));
    socket.serverClose(1001, 'going away');
    const frames = [];
    for await (const frame of transport.frames()) {
      frames.push(frame[0]);
    }
    expect(frames).toEqual([1, 2]);
    expect(await transport.closed).toEqual({ code: 1001, reason: 'going away', local: false });
  });

  it('holds data frames while the socket buffer is full', async () => {
    const { transport, socket } = await connected();
    socket.bufferedAmount = 500;
    let sent = false;
    const pending = transport.sendData(Uint8Array.of(9)).then(() => {
      sent = true;
    });
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(sent).toBe(false);
    await transport.sendControl(Uint8Array.of(1));
    expect(socket.sent.map((f) => f[0])).toEqual([1]);

    socket.bufferedAmount = 0;
    await pending;
    expect(socket.sent.map((f) => f[0])).toEqual([1, 9]);
  });

  it('fails sends once closed, including one waiting for room', async () => {
    const { transport, socket } = await connected();
    socket.bufferedAmount = 500;
    const waiting = transport.sendData(Uint8Array.of(1));
    socket.serverClose();
    await expect(waiting).rejects.toBeInstanceOf(TransportClosedError);
    await expect(transport.sendControl(Uint8Array.of(2))).rejects.toBeInstanceOf(
      TransportClosedError,
    );
  });
});

describe('keepalive', () => {
  it('pings a quiet connection and drops a silent one', async () => {
    vi.useFakeTimers();
    let now = 0;
    const clock = () => now;
    const { transport, socket } = await connected(clock);
    keepAlive(transport, { intervalMs: 300, timeoutMs: 900, now: clock });

    now = 300;
    await vi.advanceTimersByTimeAsync(300);
    const ping = decodeFrame(socket.sent[0] ?? new Uint8Array(), {
      chunkSize: 1,
      controlFrameMax: DEFAULT_CONTROL_FRAME_MAX,
    });
    expect(ping.ok && decodeMessage(ping.value)).toMatchObject({
      ok: true,
      value: { type: 'PING', body: { ts: 300 } },
    });

    now = 900;
    await vi.advanceTimersByTimeAsync(300);
    expect((await transport.closed).code).toBe(CLOSE_SILENT);
  });

  // The relay drops a connection it hears nothing from, so a client that
  // only receives (a file coming in, acks going to the host) must still ping.
  it('pings on schedule while frames keep arriving', async () => {
    vi.useFakeTimers();
    let now = 0;
    const clock = () => now;
    const { transport, socket } = await connected(clock);
    keepAlive(transport, { intervalMs: 300, timeoutMs: 900, now: clock });

    for (let t = 100; t <= 600; t += 100) {
      now = t;
      socket.receive(new Uint8Array([1]));
      await vi.advanceTimersByTimeAsync(100);
    }
    expect(socket.sent.length).toBe(2);
  });
});

describe('backoffDelay', () => {
  it('doubles from 0.5 s up to 8 s, with jitter', () => {
    expect([0, 1, 2, 3, 4, 5, 9].map((a) => backoffDelay(a, () => 1))).toEqual([
      500, 1000, 2000, 4000, 8000, 8000, 8000,
    ]);
    expect(backoffDelay(0, () => 0)).toBe(250);
  });
});

describe('maintainConnection', () => {
  it('reconnects after a drop and stops when the session says so', async () => {
    const states: ConnectionState[] = [];
    let handshakes = 0;
    const controller = new AbortController();
    const loop = maintainConnection(
      () => connectWebSocket(URL, options),
      {
        onConnected: () => {
          handshakes += 1;
          return Promise.resolve(handshakes < 3 ? 'keep' : 'stop');
        },
        onStateChange: (state) => states.push(state),
      },
      controller.signal,
      { random: () => 0, keepalive: { intervalMs: 60_000 } },
    );
    for (let i = 0; i < 3; i += 1) {
      await vi.waitFor(() => {
        expect(FakeWebSocket.instances).toHaveLength(i + 1);
      });
      FakeWebSocket.latest().open();
      if (i < 2) {
        await vi.waitFor(() => {
          expect(states.at(-1)).toBe('connected');
        });
        FakeWebSocket.latest().serverClose();
      }
    }
    await loop;
    expect(handshakes).toBe(3);
    expect(states.at(-1)).toBe('stopped');
    expect(FakeWebSocket.latest().readyState).toBe(FakeWebSocket.latest().CLOSED);
  });

  it('stops retrying when aborted', async () => {
    const controller = new AbortController();
    const states: ConnectionState[] = [];
    const loop = maintainConnection(
      () => connectWebSocket(URL, options),
      { onConnected: () => Promise.resolve('keep'), onStateChange: (s) => states.push(s) },
      controller.signal,
    );
    await vi.waitFor(() => {
      expect(FakeWebSocket.instances).toHaveLength(1);
    });
    FakeWebSocket.latest().serverClose();
    await vi.waitFor(() => {
      expect(states.at(-1)).toBe('waiting');
    });
    controller.abort();
    await loop;
    expect(states.at(-1)).toBe('stopped');
    expect(FakeWebSocket.instances).toHaveLength(1);
  });
});
