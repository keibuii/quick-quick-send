// The open room on the main thread: worker events in, screen state out, and
// every command the screens can give.

import type { CommandFailure, SavedRoom, SessionClient, SharedCode } from '../../core/client';
import type { FileId } from '../../core/protocol';
import type { RoomEvent, SeatState } from '../../core/session';
import { err, ok, type Result } from '../../lib/result';
import type { RoomTarget } from './invite-url';
import { reduce } from './reduce';
import { changeIncoming, changeOutgoing, withoutIncoming } from './reduce-files';
import { withoutPeer } from './reduce-peers';
import { openRoom, type Invite, type RoomState } from './state';

/** The room this device was in when the app closed. */
export interface SavedRooms {
  /** The seat is still there, or the relay cannot be asked. */
  saved: SavedRoom | null;
  /** It is too late to go back. */
  ended: EndedRoom | null;
}

export interface EndedRoom extends SavedRoom {
  seat: Exclude<SeatState, 'held'>;
  /** Received files still on this device. */
  files: number;
}

export interface StoreOptions {
  /** Origin of the relay. */
  relay: string;
  deviceName: () => string;
  now?: () => number;
}

type Opening = Promise<Result<RoomState, CommandFailure>>;

export class RoomStore {
  private state: RoomState | null = null;
  /** Events that arrive before the command that opens their room has returned. */
  private early: RoomEvent[] | null = null;
  /** The worker runs one room: the next one waits until the last is left. */
  private leaving: Promise<unknown> = Promise.resolve();
  private readonly listeners = new Set<() => void>();

  constructor(
    private readonly client: Pick<SessionClient, 'call' | 'subscribe'>,
    private readonly options: StoreOptions,
  ) {
    client.subscribe((event) => {
      this.onEvent(event);
    });
  }

  readonly get = (): RoomState | null => this.state;

  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };

  create(): Promise<CommandFailure | null> {
    return this.open(async (common) => {
      const reply = await this.client.call('create_room', { ...common, sharedCode: true });
      return reply.ok ? ok(openRoom({ role: 'host', ...reply.value })) : reply;
    });
  }

  join({ roomCode, credential }: RoomTarget): Promise<CommandFailure | null> {
    return this.open(async (common) => {
      const reply = await this.client.call('join_room', { ...common, roomCode, credential });
      return reply.ok ? ok(openRoom({ role: 'member', roomCode })) : reply;
    });
  }

  /** Leaves a room that is over for a new one. */
  createAnother(): Promise<CommandFailure | null> {
    this.leaving = this.client.call('leave_room', null);
    return this.create();
  }

  resume({ roomCode, limits }: SavedRoom): Promise<CommandFailure | null> {
    return this.open(async (common) => {
      const reply = await this.client.call('resume_room', { ...common, roomCode });
      return reply.ok ? ok(openRoom({ ...reply.value, roomCode, limits, resumed: true })) : reply;
    });
  }

  /** The newest room this device can go back to; a browser is in one room at a time. */
  async savedRoom(): Promise<SavedRooms> {
    const reply = await this.client.call('saved_rooms', null);
    const rooms = reply.ok ? reply.value : [];
    const saved = rooms.toSorted((a, b) => b.createdAt - a.createdAt)[0];
    if (saved === undefined) {
      return { saved: null, ended: null };
    }
    const { roomCode } = saved;
    const checked = await this.client.call('check_saved_room', {
      relay: this.options.relay,
      roomCode,
    });
    if (!checked.ok || checked.value === 'held') {
      return { saved, ended: null };
    }
    const received = await this.receivedFiles();
    const files = received.filter((f) => f.roomCode === roomCode).length;
    return { saved: null, ended: { ...saved, seat: checked.value, files } };
  }

  /** Gives up the seat (or closes the room) without showing it again. */
  async forget(roomCode: string): Promise<void> {
    const { relay, deviceName } = this.options;
    const args = { relay, deviceName: deviceName(), roomCode };
    this.leaving = this.client
      .call('resume_room', args)
      .then(() => this.client.call('leave_room', null));
    await this.leaving;
  }

  /** The room disappears at once; telling the relay may take a moment. */
  async leave(): Promise<void> {
    this.set(null);
    this.leaving = this.client.call('leave_room', null);
    await this.leaving;
  }

  async approve(peerId: number, approved: boolean): Promise<void> {
    await this.client.call('approve', { peerId, approved });
    if (!approved) {
      this.change((s) => withoutPeer(s, peerId));
    }
  }

  async kick(peerId: number): Promise<void> {
    const reply = await this.client.call('kick', { peerId });
    if (reply.ok) {
      this.change((s) => withoutPeer(s, peerId));
    }
  }

  async lock(locked: boolean): Promise<void> {
    const reply = await this.client.call('lock_room', { locked });
    if (reply.ok) {
      this.change((s) => ({ ...s, locked }));
    }
  }

  async enableSharedCode(enabled: boolean): Promise<void> {
    const reply = await this.client.call('set_shared_code', { enabled });
    if (reply.ok) {
      const withCode = (code: SharedCode | null) => (code === null ? null : { ...code, enabled });
      this.change((s) => ({ ...s, code: withCode(s.code) }));
    }
  }

  async invite(name: string, autoApprove: boolean): Promise<Result<Invite, CommandFailure>> {
    const reply = await this.client.call('add_invite', { name, autoApprove });
    if (!reply.ok) {
      return err(reply.error);
    }
    const invite = { name, ...reply.value };
    this.change((s) => ({ ...s, invites: [...s.invites, invite] }));
    return ok(invite);
  }

  async revokeInvite(inviteId: string): Promise<void> {
    const reply = await this.client.call('remove_invite', { inviteId });
    if (reply.ok) {
      this.change((s) => ({ ...s, invites: s.invites.filter((i) => i.inviteId !== inviteId) }));
    }
  }

  async send(files: File[]): Promise<void> {
    await this.client.call('send_files', { files });
  }

  async startNow(fileIds: readonly FileId[]): Promise<void> {
    const started = { startsAt: null };
    this.change((s) => fileIds.reduce((next, id) => changeOutgoing(next, id, started), s));
    await Promise.all(fileIds.map((fileId) => this.client.call('start_now', { fileId })));
  }

  /** Takes `wanted` and turns the other offers down. */
  async answerOffers(offered: readonly FileId[], wanted: ReadonlySet<FileId>): Promise<void> {
    this.change((s) =>
      offered.reduce(
        (next, id) =>
          wanted.has(id)
            ? changeIncoming(next, id, { state: 'receiving' })
            : withoutIncoming(next, id),
        s,
      ),
    );
    for (const fileId of offered) {
      await this.client.call(wanted.has(fileId) ? 'accept_file' : 'reject_file', { fileId });
    }
  }

  /** Matches picked files with those lost in a reload; returns how many are still missing. */
  async reattach(missing: readonly FileId[], files: readonly File[]): Promise<number> {
    const left = [...files];
    let unmatched = 0;
    for (const fileId of missing) {
      const match = await this.firstMatch(fileId, left);
      if (match === undefined) {
        unmatched += 1;
      } else {
        left.splice(left.indexOf(match), 1);
        this.change((s) => changeOutgoing(s, fileId, { needsSource: false }));
      }
    }
    return unmatched;
  }

  /** Shown at once: while offline, the worker answers only after reconnecting. */
  async dropFiles(fileIds: readonly FileId[]): Promise<void> {
    const stopped = { stopped: true };
    this.change((s) => fileIds.reduce((next, id) => changeOutgoing(next, id, stopped), s));
    await Promise.all(fileIds.map((fileId) => this.client.call('cancel_file', { fileId })));
  }

  async openReceived(roomCode: string, fileId: FileId): Promise<File | null> {
    const reply = await this.client.call('open_received', { roomCode, fileId });
    return reply.ok ? reply.value : null;
  }

  async receivedFiles() {
    const reply = await this.client.call('received_files', null);
    return reply.ok ? reply.value : [];
  }

  async deleteReceived(roomCode: string, fileIds: readonly FileId[]): Promise<void> {
    for (const fileId of fileIds) {
      await this.client.call('release_received', { roomCode, fileId });
    }
  }

  async zipReceived(roomCode: string, fileIds: readonly FileId[]): Promise<File | null> {
    const reply = await this.client.call('zip_received', { roomCode, fileIds: [...fileIds] });
    return reply.ok ? reply.value : null;
  }

  async markSaved(roomCode: string, fileIds: readonly FileId[]): Promise<void> {
    this.change((s) => fileIds.reduce((next, id) => changeIncoming(next, id, { saved: true }), s));
    await this.client.call('mark_saved', { roomCode, fileIds: [...fileIds] });
  }

  dismissNotice(id: number): void {
    this.change((s) => ({ ...s, notices: s.notices.filter((n) => n.id !== id) }));
  }

  private async firstMatch(fileId: FileId, files: readonly File[]): Promise<File | undefined> {
    for (const file of files) {
      const reply = await this.client.call('reattach_file', { fileId, file });
      if (reply.ok && reply.value) {
        return file;
      }
    }
    return undefined;
  }

  private async open(
    command: (common: { relay: string; deviceName: string }) => Opening,
  ): Promise<CommandFailure | null> {
    await this.leaving;
    const early: RoomEvent[] = [];
    this.early = early;
    const { relay, deviceName } = this.options;
    const opened = await command({ relay, deviceName: deviceName() });
    this.early = null;
    if (!opened.ok) {
      return opened.error;
    }
    this.set(early.reduce((state, event) => reduce(state, event, this.now()), opened.value));
    return null;
  }

  private onEvent(event: RoomEvent): void {
    if (this.early !== null) {
      this.early.push(event);
      return;
    }
    this.change((s) => reduce(s, event, this.now()));
    if (event.type === 'pairing_failed') {
      // The worker keeps the seat until told otherwise.
      void this.client.call('leave_room', null);
    }
  }

  private now(): number {
    return (this.options.now ?? Date.now)();
  }

  private change(update: (state: RoomState) => RoomState): void {
    if (this.state !== null) {
      this.set(update(this.state));
    }
  }

  private set(state: RoomState | null): void {
    this.state = state;
    for (const listener of this.listeners) {
      listener();
    }
  }
}
