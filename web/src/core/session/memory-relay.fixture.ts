// An in-memory relay for session tests: seats, approval, file routing and
// fan-out, as crates/qqs-relay does them (without limits and timers).

import type { ControlBody, FileId, Message } from '../protocol';
import { ScriptedTransport, TEST_LIMITS, type Sent } from './session.fixture';

const HOST = 1;
const GRACE_SECONDS = 60;
/** What a member may send before it is approved. */
const FROM_PENDING = new Set<Message['type']>(['PAKE_MSG', 'KEY_CONFIRM', 'LEAVE_ROOM']);

interface Seat {
  transport: ScriptedTransport;
  token: string;
  connected: boolean;
  approved: boolean;
  deviceName: string;
  inviteId: string | undefined;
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
  /** INVITE_UPDATEs from the host, in order. */
  readonly inviteUpdates: ControlBody<'INVITE_UPDATE'>[] = [];
  onChunk: (count: number) => void = () => undefined;
  /** Runs before a KEY_WRAP is forwarded to `to`. */
  onKeyWrap: (to: number) => void = () => undefined;
  private readonly seats = new Map<number, Seat>();
  private nextPeer = HOST + 1;

  connect(): ScriptedTransport {
    const transport = new ScriptedTransport();
    let peerId = 0;
    transport.onSend = (sent) => {
      if (sent.message.type === 'HELLO') {
        const body = { protocol_version: 2, capabilities: ['ws'] };
        transport.deliver(0, { type: 'HELLO', body });
      } else if (sent.message.type === 'JOIN_ROOM') {
        peerId = this.join(transport, sent.message.body);
      } else if (this.seats.get(peerId)?.transport === transport) {
        this.route(peerId, sent);
      }
    };
    void transport.closed.then(() => {
      const seat = this.seats.get(peerId);
      if (seat?.transport === transport && !seat.approved) {
        // Like the relay: a member not approved yet loses its seat at once.
        this.seats.delete(peerId);
        this.tellLeft(HOST, peerId, 'disconnected', 0);
      } else if (seat?.transport === transport) {
        seat.connected = false;
        for (const to of peerId === HOST ? this.members() : [HOST]) {
          this.tellLeft(to, peerId, 'disconnected', GRACE_SECONDS);
        }
      }
    });
    return transport;
  }

  /** The network drops `peerId`; its seat stays if it was approved. */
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
      connected: true,
      token: `token-${String(peerId)}`,
      approved: peerId === HOST,
      deviceName: request.device_name,
      inviteId: request.invite_id,
    };
    seat.transport = transport;
    seat.connected = true;
    this.seats.set(peerId, seat);
    const limits = { ...TEST_LIMITS, chunk_size: this.chunkSize };
    transport.deliver(0, {
      type: 'ROOM_JOINED',
      body: {
        peer_id: peerId,
        session_token: seat.token,
        limits,
        send_policy: 'host_and_members',
        ...(peerId === HOST ? { members: this.members(), ...this.idle() } : {}),
      },
    });
    if (peerId === HOST) {
      this.reintroduce();
    } else {
      this.tellJoined(HOST, peerId, known !== undefined);
      if (this.seats.get(HOST)?.connected === false) {
        this.tellLeft(peerId, HOST, 'disconnected', GRACE_SECONDS);
      }
    }
    return peerId;
  }

  private idle(): { idle_seconds_left?: number } {
    return this.members().length > 0 ? {} : { idle_seconds_left: TEST_LIMITS.idle_ttl_seconds };
  }

  private members(): number[] {
    return [...this.seats.keys()].filter((id) => id !== HOST);
  }

  /** The host joined (again): it hears about everybody, and they about it. */
  private reintroduce(): void {
    for (const member of this.members()) {
      if (this.seats.get(member)?.connected === true) {
        this.tellJoined(HOST, member, true);
        this.tellJoined(member, HOST, true);
      } else {
        this.tellLeft(HOST, member, 'disconnected', GRACE_SECONDS);
      }
    }
  }

  private tellJoined(to: number, peerId: number, reconnect: boolean): void {
    const seat = this.seats.get(peerId);
    const body = {
      peer_id: peerId,
      device_name: peerId === HOST ? '' : (seat?.deviceName ?? ''),
      reconnect,
      ...(seat?.inviteId === undefined ? {} : { invite_id: seat.inviteId }),
    };
    this.deliver(to, peerId, { type: 'PEER_JOINED', body });
  }

  private tellLeft(to: number, peerId: number, reason: 'left' | 'disconnected', grace: number) {
    const body = { peer_id: peerId, reason, grace_seconds: grace };
    this.deliver(to, 0, { type: 'PEER_LEFT', body });
  }

  private route(from: number, { to, message }: Sent): void {
    const approved = this.seats.get(from)?.approved === true;
    if (!approved && !FROM_PENDING.has(message.type)) {
      throw new Error(`${message.type} from a member not approved yet`);
    }
    if (message.type === 'CLOSE_ROOM') {
      for (const peerId of this.seats.keys()) {
        this.deliver(peerId, 0, { type: 'ROOM_CLOSED', body: { reason: 'closed_by_host' } });
      }
    } else if (message.type === 'LEAVE_ROOM') {
      this.seats.delete(from);
      this.tellLeft(HOST, from, 'left', 0);
    } else if (message.type === 'PEER_APPROVE') {
      const seat = this.seats.get(to);
      if (seat !== undefined) seat.approved = message.body.approved;
      this.deliver(to, from, message);
    } else if (message.type === 'INVITE_UPDATE') {
      this.inviteUpdates.push(message.body);
    } else if (message.type === 'FILE_ANNOUNCE') {
      this.announce(from, message.body);
    } else if (message.type === 'DATA_CHUNK' || message.type === 'FILE_DONE') {
      this.fanOut(from, to, message);
    } else if (message.type === 'KEY_WRAP') {
      this.files.get(message.body.file_id)?.subscribers.add(to);
      this.onKeyWrap(to);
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
