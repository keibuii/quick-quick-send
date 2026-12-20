// The worker's end: runs at most one room session and carries out commands.

import { utf8 } from '../../lib/bytes';
import { err, ok, type Result } from '../../lib/result';
import { PAKE_MODE, parseSecret, toBase64Url } from '../crypto';
import {
  checkSeat,
  createRoom,
  fetchLimits,
  fileInfo,
  HostCode,
  HostSession,
  MemberSession,
  type MemberOptions,
  type RoomEvent,
  type SessionDeps,
} from '../session';
import type { OpfsDirectory } from '../storage/opfs';
import { listReceived, openReceived, releaseReceived, zipReceived } from '../storage/received';
import { closeRoom } from '../storage/retention';
import { listSessions, loadSession, type SessionRecord } from '../storage/sessions';
import { markSaved } from '../storage/transfers';
import { TransportClosedError, type Transport } from '../transport';
import type {
  Args,
  CommandFailure,
  CommandName,
  Credential,
  LocalCode,
  Reply,
  SharedCode,
} from './commands';
import type { Release } from './room-lock';

export interface ServiceDeps {
  db: IDBDatabase;
  root: OpfsDirectory;
  connect(url: string): Promise<Result<Transport, unknown>>;
  lockRoom(): Promise<Release | null>;
  emit(event: RoomEvent): void;
  fetch?: typeof fetch;
  /** Timings, for tests. */
  session?: Pick<SessionDeps, 'freeBytes' | 'tuning' | 'reconnect'>;
}

interface OpenRoom {
  session: HostSession | MemberSession;
  stopper: AbortController;
  ended: Promise<void>;
}

type Handlers = { [K in CommandName]: (args: Args<K>) => Promise<Reply<K>> };

export class SessionService {
  private room: OpenRoom | null = null;
  /** Between a command that opens a room and the open room. */
  private opening = false;

  constructor(private readonly deps: ServiceDeps) {}

  /** Never rejects: a bug or a lost connection becomes a failure reply. */
  async handle<K extends CommandName>(name: K, args: Args<K>): Promise<Reply<K>> {
    try {
      return await this.handlers[name](args);
    } catch (error) {
      return error instanceof TransportClosedError
        ? failure('DISCONNECTED', 'not connected')
        : failure('INTERNAL', error instanceof Error ? error.name : 'unknown error');
    }
  }

  private readonly handlers: Handlers = {
    limits: ({ relay }) => fetchLimits(relay, this.deps.fetch),
    create_room: (args) => this.opened((release) => this.createRoom(args, release)),
    join_room: (args) => this.opened((release) => this.joinRoom(args, release)),
    saved_rooms: async () => {
      const sessions = await listSessions(this.deps.db);
      return ok(
        sessions.map((s) => ({
          roomCode: s.room_code,
          role: s.role,
          createdAt: s.created_at,
          limits: s.limits ?? null,
        })),
      );
    },
    check_saved_room: (args) => this.checkSavedRoom(args),
    resume_room: (args) => this.opened((release) => this.resumeRoom(args, release)),
    suspend_room: async () => {
      this.room?.stopper.abort();
      await this.room?.ended;
      return DONE;
    },
    leave_room: async () => {
      await this.room?.session.leave();
      await this.room?.ended;
      return DONE;
    },

    approve: ({ peerId, approved }) => this.asHost((s) => s.approve(peerId, approved)),
    kick: ({ peerId }) => this.asHost((s) => s.kick(peerId)),
    lock_room: ({ locked }) => this.asHost((s) => s.lock(locked)),
    add_invite: async ({ name, autoApprove }) => {
      const host = this.host();
      return host === null ? NO_ROOM : ok(await host.addInvite(name, autoApprove));
    },
    remove_invite: ({ inviteId }) => this.asHost((s) => s.removeInvite(inviteId)),
    set_shared_code: ({ enabled }) => this.asHost((s) => s.enableSharedCode(enabled)),

    send_files: ({ files, targets }) =>
      this.inRoom((s) =>
        s instanceof HostSession ? s.sendFiles(files, targets) : s.sendFiles(files),
      ),
    start_now: ({ fileId }) =>
      this.inRoom((s) => {
        s.startNow(fileId);
        return Promise.resolve();
      }),
    accept_file: async ({ fileId }) =>
      this.room === null ? NO_ROOM : ok(await this.room.session.acceptFile(fileId)),
    reject_file: ({ fileId }) => this.inRoom((s) => s.rejectFile(fileId)),
    cancel_file: ({ fileId }) => this.inRoom((s) => s.cancelFile(fileId)),
    reattach_file: async ({ fileId, file }) =>
      this.room === null ? NO_ROOM : ok(await this.room.session.reattachFile(fileId, file)),

    received_files: async () => {
      const records = await listReceived(this.deps.db);
      return ok(
        records.map((r) => ({
          roomCode: r.room_code,
          file: fileInfo(r),
          saved: r.saved_at !== undefined,
        })),
      );
    },
    mark_saved: async ({ roomCode, fileIds }) => {
      await markSaved(this.deps.db, roomCode, fileIds);
      return DONE;
    },
    open_received: async ({ roomCode, fileId }) =>
      ok(await openReceived(this.deps.db, this.deps.root, roomCode, fileId)),
    zip_received: async ({ roomCode, fileIds }) =>
      ok(await zipReceived(this.deps.db, this.deps.root, roomCode, fileIds)),
    release_received: async ({ roomCode, fileId }) => {
      await releaseReceived(this.deps.db, this.deps.root, roomCode, fileId);
      return DONE;
    },
  };

  private async checkSavedRoom({
    relay,
    roomCode,
  }: Args<'check_saved_room'>): Promise<Reply<'check_saved_room'>> {
    const { db, root } = this.deps;
    const saved = await loadSession(db, roomCode);
    if (saved === undefined) {
      return NO_ROOM;
    }
    const seat = await checkSeat(relay, roomCode, saved.session_token, this.deps.fetch);
    if (seat.ok && seat.value !== 'held') {
      await closeRoom(db, root, roomCode);
    }
    return seat;
  }

  private async createRoom(
    { relay, deviceName, sharedCode }: Args<'create_room'>,
    release: Release,
  ): Promise<Reply<'create_room'>> {
    const created = await createRoom(relay, { shared_code: sharedCode }, this.deps.fetch);
    if (!created.ok) {
      return created;
    }
    const { room_code: roomCode, host_token: hostToken, limits } = created.value;
    const code = new HostCode(sharedCode);
    const options = { roomCode, hostToken, deviceName, code };
    this.start(relay, release, (deps) => new HostSession(deps, options));
    return ok({ roomCode, code: shown(code), limits });
  }

  private joinRoom(
    { relay, roomCode, deviceName, credential }: Args<'join_room'>,
    release: Release,
  ): Reply<'join_room'> {
    const pairing = pairingOf(credential);
    if (pairing === null) {
      return failure('BAD_LINK', 'the secret in the link is damaged');
    }
    const options = { roomCode, deviceName, ...pairing };
    this.start(relay, release, (deps) => new MemberSession(deps, options));
    return DONE;
  }

  private async resumeRoom(
    { relay, roomCode, deviceName }: Args<'resume_room'>,
    release: Release,
  ): Promise<Reply<'resume_room'>> {
    const saved = await loadSession(this.deps.db, roomCode);
    if (saved === undefined) {
      return NO_ROOM;
    }
    const role = saved.role;
    if (role === 'member') {
      // Never used: the pair key was saved, so there is no pairing.
      const pairing = { mode: PAKE_MODE.pin, password: new Uint8Array(0), inviteId: null };
      const options = { roomCode, deviceName, ...pairing };
      this.start(relay, release, (deps) => new MemberSession(deps, options), saved);
      return ok({ role, code: null });
    }
    const code = new HostCode(saved.shared_code ?? true);
    const options = { roomCode, hostToken: saved.host_token ?? '', deviceName, code };
    this.start(relay, release, (deps) => new HostSession(deps, options), saved);
    return ok({ role, code: shown(code) });
  }

  /** Frees the lock when the session ends. */
  private start(
    relay: string,
    release: Release,
    make: (deps: SessionDeps) => HostSession | MemberSession,
    saved?: SessionRecord,
  ): void {
    const { db, root } = this.deps;
    const session = make({
      ...this.deps.session,
      db,
      root,
      emit: (event) => {
        this.deps.emit(event);
      },
      connect: () => this.deps.connect(webSocketUrl(relay)),
      ...(saved === undefined ? {} : { saved }),
    });
    const stopper = new AbortController();
    const room: OpenRoom = {
      session,
      stopper,
      ended: session.run(stopper.signal).finally(() => {
        release();
        this.room = this.room === room ? null : this.room;
      }),
    };
    this.room = room;
  }

  /** Locks before `open` runs, so the relay never gets a room this browser may not use. */
  private async opened<T>(
    open: (release: Release) => Result<T, CommandFailure> | Promise<Result<T, CommandFailure>>,
  ): Promise<Result<T, CommandFailure>> {
    if (this.inUse() || this.opening) {
      return failure('ROOM_OPEN', 'leave the open room first');
    }
    this.opening = true;
    let release: Release | null = null;
    try {
      release = await this.deps.lockRoom();
      return release === null ? IN_USE : await open(release);
    } finally {
      this.opening = false;
      if (!this.inUse()) {
        release?.();
      }
    }
  }

  private inUse(): boolean {
    return this.room !== null;
  }

  private host(): HostSession | null {
    return this.room?.session instanceof HostSession ? this.room.session : null;
  }

  private async asHost(action: (session: HostSession) => Promise<void>) {
    const host = this.host();
    if (host === null) {
      return NO_ROOM;
    }
    await action(host);
    return DONE;
  }

  private async inRoom(action: (session: OpenRoom['session']) => Promise<void>) {
    if (this.room === null) {
      return NO_ROOM;
    }
    await action(this.room.session);
    return DONE;
  }
}

function failure(code: LocalCode, message: string): Result<never, CommandFailure> {
  return err({ code, message });
}

const DONE = ok(null);
const NO_ROOM = failure('NO_ROOM', 'no such room is open');
const IN_USE = failure('ROOM_IN_USE', 'another tab has a room open');

function shown(code: HostCode): SharedCode {
  return {
    enabled: code.sharedCodeEnabled,
    pin: code.pin,
    secret: toBase64Url(code.roomSecret),
  };
}

function webSocketUrl(relay: string): string {
  return `${relay.replace(/^http/, 'ws')}/v1/ws`;
}

function pairingOf(
  credential: Credential,
): Pick<MemberOptions, 'mode' | 'password' | 'inviteId'> | null {
  if (credential.kind === 'pin') {
    return { mode: PAKE_MODE.pin, password: utf8(credential.pin), inviteId: null };
  }
  const password = parseSecret(credential.secret);
  if (password === null) {
    return null;
  }
  return credential.kind === 'link'
    ? { mode: PAKE_MODE.roomSecret, password, inviteId: null }
    : { mode: PAKE_MODE.invite, password, inviteId: credential.inviteId };
}
