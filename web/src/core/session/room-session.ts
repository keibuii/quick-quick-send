// One device's life in a room: connection, files and what is saved for a
// reload. Host and member add their side of pairing (host-session.ts,
// member-session.ts). Runs in the transfer worker.

import type { Result } from '../../lib/result';
import { encodeFrame, encodeMessage, type FileId, type Limits, type Message } from '../protocol';
import type { OpfsDirectory } from '../storage/opfs';
import { closeRoom } from '../storage/retention';
import { saveSession, type SessionRecord, type StoredPeer } from '../storage/sessions';
import { listTransfers } from '../storage/transfers';
import type { ReceiverTuning } from '../transfer/tuning';
import type { ReconnectOptions, Transport } from '../transport';
import { RoomConnection } from './connection';
import type { RoomEvent } from './events';
import { isFileMessage, routeFileMessage } from './file-router';
import type { FilesDeps } from './files-deps';
import type { JoinRequest, Joined } from './handshake';
import type { Inbound } from './inbound';
import { IncomingFiles } from './incoming-files';
import { OutgoingFiles } from './outgoing-files';

/** How long leaving may wait for a connection. */
const GOODBYE_TIMEOUT_MS = 5000;

export interface SessionDeps {
  connect: () => Promise<Result<Transport, unknown>>;
  db: IDBDatabase;
  root: OpfsDirectory;
  emit(event: RoomEvent): void;
  /** Saved by this device before a reload (`loadSession`). */
  saved?: SessionRecord;
  freeBytes?: () => Promise<number | null>;
  tuning?: Partial<ReceiverTuning>;
  reconnect?: Partial<ReconnectOptions>;
}

interface Files {
  outgoing: OutgoingFiles;
  incoming: IncomingFiles;
  limits: Limits;
}

export abstract class RoomSession {
  protected readonly connection: RoomConnection;
  private files: Files | null = null;
  /** 0: never had a seat. */
  private peerId: number;
  private readonly createdAt: number;
  private limits: Limits | undefined;
  /** The room is gone for this device: nothing is kept for a reload. */
  private over = false;

  protected constructor(
    protected readonly deps: SessionDeps,
    private readonly request: JoinRequest,
  ) {
    this.peerId = deps.saved?.peer_id ?? 0;
    this.limits = deps.saved?.limits;
    this.createdAt = deps.saved?.created_at ?? Date.now();
    if (deps.saved !== undefined) {
      request.session_token = deps.saved.session_token;
    }
    this.connection = new RoomConnection({
      connect: deps.connect,
      request,
      onJoined: (joined, reconnect) => this.onJoined(joined, reconnect),
      onMessage: (inbound) => this.onMessage(inbound),
      emit: (event) => {
        this.emit(event);
      },
      ...(deps.reconnect === undefined ? {} : { reconnect: deps.reconnect }),
    });
  }

  /** The key shared with an approved peer. */
  protected abstract pairKeyOf(peerId: number): CryptoKey | undefined;
  /** Approved peers, to keep for a reload. */
  protected abstract storedPeers(): Map<number, StoredPeer>;
  /** What only one role keeps for a reload. */
  protected storedSettings(): Pick<SessionRecord, 'shared_code'> {
    return {};
  }

  /** Joined, for the first time or again. */
  protected abstract onSeated(peerId: number): Promise<void>;
  /** After `onSeated`, once files know about their targets. */
  protected abstract onFilesOpen(joined: Joined): Promise<void>;

  /** Pairing and membership messages. */
  protected abstract onRoleMessage(from: number, message: Message): Promise<void>;

  /** Resolves when the session ends; aborting `signal` keeps it for a reload. */
  async run(signal: AbortSignal): Promise<void> {
    await this.connection.run(signal);
    await this.files?.outgoing.suspend();
    await this.files?.incoming.suspend();
    if (this.over) {
      await closeRoom(this.deps.db, this.deps.root, this.request.room_code);
    }
  }

  /** Leaves for good and deletes the room's keys and unfinished files. */
  async leave(): Promise<void> {
    if (this.peerId !== 0) {
      await this.sayGoodbye();
    }
    this.end();
  }

  /** While disconnected, waits a little for the next join. */
  private async sayGoodbye(): Promise<void> {
    const frame = encodeFrame(encodeMessage(0, this.goodbye()));
    const sent = this.connection.port.sendControl(frame).catch(() => undefined);
    const timeout = new Promise((resolve) => setTimeout(resolve, GOODBYE_TIMEOUT_MS));
    await Promise.race([sent, timeout]);
  }

  /** Tells the relay that this is no lost connection. */
  protected abstract goodbye(): Message;

  /** The room is over for this device. */
  protected end(): void {
    this.over = true;
    this.connection.stop();
  }

  async acceptFile(fileId: FileId): Promise<boolean> {
    return (await this.files?.incoming.accept(fileId)) ?? false;
  }

  async rejectFile(fileId: FileId): Promise<void> {
    await this.files?.incoming.reject(fileId);
  }

  /** Sends a file now instead of waiting for targets that have not answered. */
  startNow(fileId: FileId): void {
    this.files?.outgoing.startNow(fileId);
  }

  /** Cancels a file in either direction. */
  async cancelFile(fileId: FileId): Promise<void> {
    if ((await this.files?.outgoing.cancel(fileId)) === false) {
      await this.files?.incoming.cancel(fileId);
    }
  }

  /** The `File` again after a reload; `false` if it is not the same one. */
  async reattachFile(fileId: FileId, file: File): Promise<boolean> {
    return (await this.files?.outgoing.reattach(fileId, file)) ?? false;
  }

  protected async offer(files: readonly File[], targets: readonly number[]): Promise<void> {
    if (this.files !== null && targets.length > 0) {
      await this.files.outgoing.offer(files, targets, this.files.limits.chunk_size);
    }
  }

  protected onPeerGone(peerId: number): void {
    this.files?.outgoing.onPeerGone(peerId);
  }

  protected async onPeerBack(peerId: number): Promise<void> {
    await this.files?.outgoing.onPeerBack(peerId);
  }

  protected emit(event: RoomEvent): void {
    if (event.type === 'join_refused' && event.retryAfter === undefined) {
      this.over = true;
    }
    this.deps.emit(event);
  }

  protected async save(): Promise<void> {
    const peers = this.storedPeers();
    const { room_code, role, session_token, host_token } = this.request;
    if (session_token === undefined || (role === 'member' && peers.size === 0)) {
      return;
    }
    await saveSession(this.deps.db, {
      room_code,
      role,
      peer_id: this.peerId,
      session_token,
      ...(host_token === undefined ? {} : { host_token }),
      ...this.storedSettings(),
      peers,
      created_at: this.createdAt,
      ...(this.limits === undefined ? {} : { limits: this.limits }),
    });
  }

  private async onJoined(joined: Joined, reconnect: boolean): Promise<void> {
    this.peerId = joined.peerId;
    this.limits = joined.limits;
    await this.onSeated(joined.peerId);
    await this.save();
    this.files ??= await this.openFiles(joined);
    await this.onFilesOpen(joined);
    if (reconnect || this.deps.saved !== undefined) {
      // Not awaited: these sends may have to wait for yet another join.
      void this.files.outgoing.onRejoined();
      void this.files.incoming.onRejoined();
    }
  }

  private async openFiles({ peerId, limits }: Joined): Promise<Files> {
    const { db, root, freeBytes, tuning } = this.deps;
    const deps: FilesDeps = {
      roomCode: this.request.room_code,
      ownPeerId: peerId,
      db,
      port: this.connection.port,
      send: (to, message) => this.connection.send(to, message),
      pairKeyOf: (id) => this.pairKeyOf(id),
      emit: (event) => {
        this.emit(event);
      },
    };
    const outgoing = new OutgoingFiles(deps);
    const incoming = new IncomingFiles({
      ...deps,
      root,
      limits,
      ...(freeBytes === undefined ? {} : { freeBytes }),
      ...(tuning === undefined ? {} : { tuning }),
    });
    if (this.deps.saved !== undefined) {
      // Older files belong to an earlier seat in this room, or to an earlier
      // room with the same code: the relay refuses messages about them.
      const stored = await listTransfers(db, deps.roomCode);
      const records = stored.filter((r) => r.updated_at >= this.createdAt);
      outgoing.restore(records.filter((r) => r.direction === 'out'));
      await incoming.restore(records.filter((r) => r.direction === 'in'));
    }
    return { outgoing, incoming, limits };
  }

  private async onMessage({ from, message }: Inbound): Promise<void> {
    if (isFileMessage(message)) {
      if (this.files !== null) {
        await routeFileMessage(this.files, from, message);
      }
    } else if (message.type === 'ROOM_CLOSED') {
      this.emit({ type: 'room_closed', reason: message.body.reason });
      this.end();
    } else if (message.type === 'ERROR') {
      await this.onRelayError(message.body);
    } else {
      await this.onRoleMessage(from, message);
    }
  }

  private async onRelayError(body: Extract<Message, { type: 'ERROR' }>['body']): Promise<void> {
    const { code, message, file_id, retry_after } = body;
    const handled = file_id !== undefined && (await this.files?.outgoing.onRelayError(file_id));
    if (handled !== true) {
      const error = { type: 'relay_error' as const, code, message };
      this.emit(retry_after === undefined ? error : { ...error, retryAfter: retry_after });
    }
  }
}
