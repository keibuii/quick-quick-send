// In-memory stand-ins for a relay connection, for session tests.

import type { Bytes } from '../../lib/bytes';
import {
  decodeFrame,
  decodeMessage,
  DEFAULT_CONTROL_FRAME_MAX,
  encodeFrame,
  encodeMessage,
  type Message,
} from '../protocol';
import { TransportClosedError, type CloseInfo, type Transport } from '../transport';
import { FrameQueue } from '../transport/frame-queue';

const LIMITS = { chunkSize: 1 << 20, controlFrameMax: DEFAULT_CONTROL_FRAME_MAX };

export interface Sent {
  to: number;
  message: Message;
}

/** A transport whose far end is the test: it reads what we sent and scripts replies. */
export class ScriptedTransport implements Transport {
  readonly kind = 'ws';
  readonly sent: Sent[] = [];
  lastReceivedAt = 0;
  readonly closed: Promise<CloseInfo>;
  private readonly queue = new FrameQueue();
  private resolveClosed: (info: CloseInfo) => void = () => undefined;
  private isClosed = false;
  /** Called with each message we send, so a test can answer it. */
  onSend: (sent: Sent) => void = () => undefined;

  constructor() {
    this.closed = new Promise((resolve) => (this.resolveClosed = resolve));
  }

  sendControl(frame: Bytes): Promise<void> {
    return this.record(frame);
  }

  sendData(frame: Bytes): Promise<void> {
    return this.record(frame);
  }

  frames(): AsyncIterable<Bytes> {
    return this.queue;
  }

  close(code = 1000, reason = ''): void {
    this.drop({ code, reason, local: true });
  }

  /** The relay sends `message` from `from`. */
  deliver(from: number, message: Message): void {
    this.queue.push(encodeFrame(encodeMessage(from, message)));
  }

  /** The network drops the connection. */
  drop(info: CloseInfo = { code: 1006, reason: '', local: false }): void {
    if (!this.isClosed) {
      this.isClosed = true;
      this.queue.end();
      this.resolveClosed(info);
    }
  }

  private record(frame: Bytes): Promise<void> {
    if (this.isClosed) {
      return Promise.reject(new TransportClosedError());
    }
    const decoded = decodeFrame(frame, LIMITS);
    const message = decoded.ok ? decodeMessage(decoded.value) : decoded;
    if (!decoded.ok || !message.ok) {
      throw new Error('sent an undecodable frame');
    }
    const sent = { to: decoded.value.peerId, message: message.value };
    this.sent.push(sent);
    this.onSend(sent);
    return Promise.resolve();
  }
}

/** Answers HELLO and JOIN_ROOM the way the relay does. */
export function relayHandshake(transport: ScriptedTransport, peerId: number, token: string) {
  transport.onSend = ({ message }) => {
    if (message.type === 'HELLO') {
      transport.deliver(0, { type: 'HELLO', body: { protocol_version: 2, capabilities: ['ws'] } });
    }
    if (message.type === 'JOIN_ROOM') {
      transport.deliver(0, {
        type: 'ROOM_JOINED',
        body: {
          peer_id: peerId,
          session_token: token,
          limits: TEST_LIMITS,
          send_policy: 'host_and_members',
        },
      });
    }
  };
}

export const TEST_LIMITS = {
  mode: 'normal' as const,
  max_file_size: 2 ** 30,
  max_files_per_room: 100,
  max_room_upload: 2 ** 31,
  max_receivers: 5,
  chunk_size: 256 * 1024,
  idle_ttl_seconds: 900,
  disconnect_grace_seconds: 600,
};
