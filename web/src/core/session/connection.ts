// One room session's link to the relay: keeps it connected, joins (again
// with the session token after a drop), and feeds every frame onward.

import type { Bytes } from '../../lib/bytes';
import type { Result } from '../../lib/result';
import {
  DEFAULT_CONTROL_FRAME_MAX,
  encodeFrame,
  encodeMessage,
  isFatal,
  type FrameLimits,
  type Message,
} from '../protocol';
import {
  maintainConnection,
  TransportClosedError,
  type ReconnectOptions,
  type Transport,
  type Verdict,
} from '../transport';
import type { RoomEvent } from './events';
import { join, type JoinRequest, type Joined } from './handshake';
import { decodeInbound, type Inbound } from './inbound';

export interface ConnectionDeps {
  connect: () => Promise<Result<Transport, unknown>>;
  /** Updated in place with each new `session_token`. */
  request: JoinRequest;
  onJoined(joined: Joined, reconnect: boolean): Promise<void>;
  onMessage(inbound: Inbound): Promise<void>;
  emit(event: RoomEvent): void;
  reconnect?: Partial<ReconnectOptions>;
}

export class RoomConnection {
  private transport: Transport | null = null;
  private joinedOnce = false;
  private readonly stopper = new AbortController();

  constructor(private readonly deps: ConnectionDeps) {}

  /** Resolves when the session ends: `signal` aborted, room closed, kicked or refused. */
  run(signal: AbortSignal): Promise<void> {
    signal.addEventListener('abort', () => {
      this.stop();
    });
    return maintainConnection(
      () => this.deps.connect(),
      {
        onConnected: (transport) => this.onConnected(transport),
        onStateChange: (state, detail) => {
          const retry = detail?.retryInMs;
          this.deps.emit(
            retry === undefined
              ? { type: 'connection', state }
              : { type: 'connection', state, retryInMs: retry },
          );
        },
      },
      this.stopper.signal,
      this.deps.reconnect,
    );
  }

  stop(): void {
    this.stopper.abort();
    this.transport?.close();
  }

  send(peerId: number, message: Message): Promise<void> {
    return this.transport?.sendControl(encodeFrame(encodeMessage(peerId, message))) ?? closed();
  }

  sendData(frame: Bytes): Promise<void> {
    return this.transport?.sendData(frame) ?? closed();
  }

  private async onConnected(transport: Transport): Promise<Verdict> {
    const frames = transport.frames()[Symbol.asyncIterator]();
    const joined = await join(transport, frames, this.deps.request);
    if (!joined.ok) {
      if (joined.error.kind !== 'refused') {
        return 'keep';
      }
      const { code, message, retryAfter } = joined.error;
      this.deps.emit(
        retryAfter === undefined
          ? { type: 'join_refused', code, message }
          : { type: 'join_refused', code, message, retryAfter },
      );
      return 'stop';
    }
    this.deps.request.session_token = joined.value.sessionToken;
    this.transport = transport;
    const reconnect = this.joinedOnce;
    this.joinedOnce = true;
    const { peerId, limits, sendPolicy } = joined.value;
    this.deps.emit({ type: 'joined', peerId, limits, sendPolicy, reconnect });
    await this.deps.onJoined(joined.value, reconnect);
    const frameLimits = {
      chunkSize: limits.chunk_size,
      controlFrameMax: DEFAULT_CONTROL_FRAME_MAX,
    };
    void this.pump(transport, frames, frameLimits);
    return 'keep';
  }

  private async pump(
    transport: Transport,
    frames: AsyncIterator<Bytes, unknown>,
    limits: FrameLimits,
  ) {
    for (let next = await frames.next(); next.done !== true; next = await frames.next()) {
      const inbound = decodeInbound(next.value, limits);
      if (!inbound.ok) {
        // Framing errors leave the stream unusable; a bad payload is only skipped.
        if (isFatal(inbound.error)) {
          transport.close();
        }
        continue;
      }
      await this.deps.onMessage(inbound.value).catch(() => undefined);
    }
    if (this.transport === transport) {
      this.transport = null;
    }
  }
}

function closed(): Promise<never> {
  return Promise.reject(new TransportClosedError());
}
