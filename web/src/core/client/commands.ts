// What the UI can ask of the transfer worker, and the messages that carry it.
// Everything here crosses `postMessage`: plain data and `File`s only.

import type { Result } from '../../lib/result';
import type { FileId, Limits } from '../protocol';
import type { ApiFailure, FileInfo, LimitsResponse, RoomEvent, SeatState } from '../session';

/** What the host shows or puts in a link. Never goes to the relay. */
export interface SharedCode {
  /** Off: only personal invites let people in. */
  enabled: boolean;
  pin: string;
  /** base64url, for the QR code and the link fragment. */
  secret: string;
}

export interface InviteLink {
  inviteId: string;
  /** base64url, for the link fragment. */
  secret: string;
}

/** How a member got in: typed the PIN, opened the shared link or a personal one. */
export type Credential =
  | { kind: 'pin'; pin: string }
  | { kind: 'link'; secret: string }
  | ({ kind: 'invite' } & InviteLink);

export interface SavedRoom {
  roomCode: string;
  role: 'host' | 'member';
  createdAt: number;
  /** `null` if an older app version saved the room. */
  limits: Limits | null;
}

export interface ReceivedFile {
  roomCode: string;
  file: FileInfo;
  saved: boolean;
}

interface RoomTarget {
  /** Origin of the relay, such as `https://relay.example.com`. */
  relay: string;
  roomCode: string;
  deviceName: string;
}

interface FileRef {
  fileId: FileId;
}

interface StoredFileRef extends FileRef {
  roomCode: string;
}

/** Each command's arguments and result. */
export interface Commands {
  limits: { args: { relay: string }; result: LimitsResponse };
  create_room: {
    args: Omit<RoomTarget, 'roomCode'> & { sharedCode: boolean };
    result: { roomCode: string; code: SharedCode; limits: Limits };
  };
  join_room: { args: RoomTarget & { credential: Credential }; result: null };
  /** Rooms this device can go back to after a reload. */
  saved_rooms: { args: null; result: SavedRoom[] };
  /** Whether the relay still keeps the seat; if not, the room is forgotten here too. */
  check_saved_room: { args: { relay: string; roomCode: string }; result: SeatState };
  /** A host gets a new shared code: the old one was only in memory. */
  resume_room: { args: RoomTarget; result: { role: 'host' | 'member'; code: SharedCode | null } };
  /** Saves everything and disconnects, e.g. before reloading for an update. */
  suspend_room: { args: null; result: null };
  /** Leaves for good: gives up the seat, or as the host closes the room; received files stay until released. */
  leave_room: { args: null; result: null };

  // Host only.
  approve: { args: { peerId: number; approved: boolean }; result: null };
  kick: { args: { peerId: number }; result: null };
  lock_room: { args: { locked: boolean }; result: null };
  add_invite: { args: { name: string; autoApprove: boolean }; result: InviteLink };
  remove_invite: { args: { inviteId: string }; result: null };
  set_shared_code: { args: { enabled: boolean }; result: null };

  /** To `targets`, by default every approved member (host) or the host (member). */
  send_files: { args: { files: File[]; targets?: number[] }; result: null };
  start_now: { args: FileRef; result: null };
  accept_file: { args: FileRef; result: boolean };
  reject_file: { args: FileRef; result: null };
  cancel_file: { args: FileRef; result: null };
  /** `false` if it is not the same file as before the reload. */
  reattach_file: { args: FileRef & { file: File }; result: boolean };

  // Received files, also from rooms that are over.
  received_files: { args: null; result: ReceivedFile[] };
  /** They were handed to the device, which does not say what became of them. */
  mark_saved: { args: { roomCode: string; fileIds: FileId[] }; result: null };
  open_received: { args: StoredFileRef; result: File | null };
  /** All in one archive; `null` if one of them is missing. */
  zip_received: { args: { roomCode: string; fileIds: FileId[] }; result: File | null };
  release_received: { args: StoredFileRef; result: null };
}

export type CommandName = keyof Commands;
export type Args<K extends CommandName> = Commands[K]['args'];

export type LocalCode =
  /** No room is open, or not one this command applies to. */
  | 'NO_ROOM'
  /** A room is open already: leave it first. */
  | 'ROOM_OPEN'
  /** Another tab has a room open: one room at a time. */
  | 'ROOM_IN_USE'
  /** The secret in the link is damaged. */
  | 'BAD_LINK'
  /** Not connected right now. */
  | 'DISCONNECTED'
  /** The browser lacks something this app needs, or storage is off. */
  | 'UNSUPPORTED'
  | 'INTERNAL';

export type CommandFailure = ApiFailure | { code: LocalCode; message: string };

export type Reply<K extends CommandName> = Result<Commands[K]['result'], CommandFailure>;

/** Main → worker. */
export type Request = {
  [K in CommandName]: { id: number; name: K; args: Args<K> };
}[CommandName];

/** Worker → main. */
export type WorkerMessage =
  { kind: 'reply'; id: number; reply: Reply<CommandName> } | { kind: 'event'; event: RoomEvent };
