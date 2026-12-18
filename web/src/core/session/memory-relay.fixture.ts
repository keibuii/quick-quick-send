// An in-memory relay for session tests: seats, approval, file routing and
// fan-out, as crates/qqs-relay does them (without limits and timers).

import type { ControlBody, FileId, Message } from '../protocol';
import { ScriptedTransport, TEST_LIMITS, type Sent } from './session.fixture';

const HOST = 1;
const GRACE_SECONDS = 60;

interface Seat {
  transport: ScriptedTransport;
  token: string;
  approved: boolean;
  deviceName: string;
}

interface FileEntry {
  owner: number;
  targets: number[];
  subscribers: Set<number>;
}

export class MemoryRelay {
  readonly files = new Map<FileId, FileEntry>();
  chunkSize = 1024;
  /** Refuses announcements with this code. */
  refuseFiles: 'FILE_TOO_LARGE' | null = null;
  /** Chunks the owners sent so far; the hook runs before each is forwarded. */
  chunks = 0;
  onChunk: (count: number) => void = () => undefined;
  private readonly seats = new Map<number, Seat>();
  private nextPeer = HOST + 1;

  connect(): ScriptedTransport {
    const transport = new ScriptedTransport();
    let peerId = 0;
    transport.onSend = (sent) => {
      if (sent.message.type === 'HELLO') {
        const body = { protocol_version: 1, capabilities: ['ws'] };
        transport.deliver(0, { type: 'HELLO', body });
      } else if (sent.message.type === 'JOIN_ROOM') {
        peerId = this.join(transport, sent.message.body);
      } else if (this.seats.get(peerId)?.transport === transport) {
        this.route(peerId, sent);
      }
    };
    void transport.closed.then(() => {
      if (peerId !== HOST && this.seats.get(peerId)?.transport === transport) {
        const body = { reason: 'disconnected' as const, grace_seconds: GRACE_SECONDS };
        this.deliver(HOST, peerId, { type: 'PEER_LEFT', body: { peer_id: peerId, ...body } });
      }
    });
    return transport;
  }

  /** The network drops `peerId`; its seat stays. */
  drop(peerId: number): void {
    this.seats.get(peerId)?.transport.drop();
  }

  deliver(to: number, from: number, message: Message): void {
    this.seats.get(to)?.transport.deliver(from, message);
  }

  private join(transport: ScriptedTransport, request: ControlBody<'JOIN_ROOM'>): number {
    const token = request.session_token;
    const known = [...this.seats].find(([, s]) => token !== undefined && s.token === token);
    const peerId = known?.[0] ?? (request.role === 'host' ? HOST : this.nextPeer++);
    const seat: Seat = known?.[1] ?? {
      transport,
      token: `token-${String(peerId)}`,
      approved: peerId === HOST,
      deviceName: request.device_name,
    };
    seat.transport = transport;
    this.seats.set(peerId, seat);
    const limits = { ...TEST_LIMITS, chunk_size: this.chunkSize };
    transport.deliver(0, {
      type: 'ROOM_JOINED',
      body: {
        peer_id: peerId,
        session_token: seat.token,
        limits,
        send_policy: 'host_and_members',
      },
    });
    if (peerId !== HOST) {
      const body = {
        peer_id: peerId,
        device_name: seat.deviceName,
        reconnect: known !== undefined,
        ...(request.invite_id === undefined ? {} : { invite_id: request.invite_id }),
      };
      this.deliver(HOST, peerId, { type: 'PEER_JOINED', body });
    }
    return peerId;
  }

  private route(from: number, { to, message }: Sent): void {
    const approved = this.seats.get(from)?.approved === true;
    if (!approved && message.type !== 'PAKE_MSG' && message.type !== 'KEY_CONFIRM') {
      throw new Error(`${message.type} from a member not approved yet`);
    }
    if (message.type === 'CLOSE_ROOM') {
      for (const peerId of this.seats.keys()) {
        this.deliver(peerId, 0, { type: 'ROOM_CLOSED', body: { reason: 'closed_by_host' } });
      }
    } else if (message.type === 'PEER_APPROVE') {
      const seat = this.seats.get(to);
      if (seat !== undefined) seat.approved = message.body.approved;
      this.deliver(to, from, message);
    } else if (message.type === 'FILE_ANNOUNCE') {
      this.announce(from, message.body);
    } else if (message.type === 'DATA_CHUNK' || message.type === 'FILE_DONE') {
      this.fanOut(from, to, message);
    } else if (message.type === 'KEY_WRAP') {
      this.files.get(message.body.file_id)?.subscribers.add(to);
      this.deliver(to, from, message);
    } else if (message.type === 'CANCEL') {
      this.cancel(from, message.body);
    } else if ('file_id' in message.body && message.body.file_id !== undefined) {
      const file = this.files.get(message.body.file_id);
      if (file?.targets.includes(from) !== true) {
        throw new Error(`${message.type} from a peer that is not a target`);
      }
      this.deliver(file.owner, from, message);
    } else {
      this.deliver(to, from, message);
    }
  }

  private announce(from: number, body: ControlBody<'FILE_ANNOUNCE'>): void {
    const { file_id, targets } = body;
    const code = this.refuseFiles;
    if (code === null) {
      this.files.set(file_id, { owner: from, targets, subscribers: new Set() });
    }
    const ack = code === null ? { file_id, ok: true } : { file_id, ok: false, code, message: 'no' };
    this.deliver(from, 0, { type: 'FILE_ANNOUNCE_ACK', body: ack });
  }

  private fanOut(
    from: number,
    to: number,
    message: Message & { type: 'DATA_CHUNK' | 'FILE_DONE' },
  ) {
    const file = this.files.get(message.body.file_id);
    if (file?.owner !== from) {
      throw new Error(`${message.type} from a peer that does not own the file`);
    }
    if (message.type === 'DATA_CHUNK') {
      this.chunks += 1;
      this.onChunk(this.chunks);
    }
    for (const peerId of to === 0 ? file.subscribers : [to]) {
      this.deliver(peerId, from, message);
    }
  }

  private cancel(from: number, body: ControlBody<'CANCEL'>): void {
    const file = body.file_id === undefined ? undefined : this.files.get(body.file_id);
    const isOwner = file?.owner === from;
    for (const peerId of isOwner ? file.targets : [file?.owner ?? 0]) {
      this.deliver(peerId, from, { type: 'CANCEL', body });
    }
    file?.subscribers.delete(from);
    if (isOwner) file.subscribers.clear();
  }
}
