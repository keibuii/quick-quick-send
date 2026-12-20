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
import type { FramePort } from '../transfer/ports';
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
  /** Sends waiting for the next successful join. */
  private waiting: { resolve: (t: Transport) => void; reject: (e: Error) => void }[] = [];
  private ended = false;

  constructor(private readonly deps: ConnectionDeps) {}

  /** Resolves when the session ends: `signal` aborted, room closed, kicked or refused. */
  run(signal: AbortSignal): Promise<void> {
    signal.addEventListener('abort', () => {
      this.stop();
    });
    const ended = maintainConnection(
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
    return ended.finally(() => {
      this.ended = true;
      for (const { reject } of this.waiting.splice(0)) {
        reject(new TransportClosedError());
      }
    });
  }

  stop(): void {
    this.stopper.abort();
    this.transport?.close();
  }

  send(peerId: number, message: Message): Promise<void> {
    return this.transport?.sendControl(encodeFrame(encodeMessage(peerId, message))) ?? closed();
  }

  /**
   * For file transfer: holds the frame while disconnected and sends it after
   * the next join. Rejects only once the session has ended. Never await this
   * in `onJoined`: the next join cannot start before `onJoined` returns.
   */
  readonly port: FramePort = {
    sendData: (frame) => this.sendWhenJoined('sendData', frame),
    sendControl: (frame) => this.sendWhenJoined('sendControl', frame),
  };

  private async sendWhenJoined(send: keyof FramePort, frame: Bytes): Promise<void> {
    for (;;) {
      const transport = this.transport ?? (await this.nextJoin());
      try {
        await transport[send](frame);
        return;
      } catch (error) {
        if (!(error instanceof TransportClosedError)) {
          throw error;
        }
        this.forget(transport);
      }
    }
  }

  private nextJoin(): Promise<Transport> {
    return this.ended
      ? closed()
      : new Promise((resolve, reject) => this.waiting.push({ resolve, reject }));
  }

  private forget(transport: Transport): void {
    if (this.transport === transport) {
      this.transport = null;
    }
  }

  private async onConnected(transport: Transport): Promise<Verdict> {
    const frames = transport.frames()[Symbol.asyncIterator]();
    const joined = await join(transport, frames, this.deps.request);
    if (!joined.ok) {
      if (joined.error.kind !== 'refused') {
        // Unusable: close it, so the next attempt can start.
        transport.close();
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
    for (const { resolve } of this.waiting.splice(0)) {
      resolve(transport);
    }
    const reconnect = this.joinedOnce;
    this.joinedOnce = true;
    const { peerId, limits, sendPolicy, idleSecondsLeft } = joined.value;
    this.deps.emit({
      type: 'joined',
      peerId,
      limits,
      sendPolicy,
      reconnect,
      ...(idleSecondsLeft === undefined ? {} : { idleSecondsLeft }),
    });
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
    this.forget(transport);
  }
}

function closed(): Promise<never> {
  return Promise.reject(new TransportClosedError());
}
