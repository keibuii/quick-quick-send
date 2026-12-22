// Everything the screens show about the open room. Built from worker events
// by `reduce`; holds no keys and no file contents.

import type { InviteLink, SharedCode } from '../../core/client';
import type { ErrorCode, FileId, Limits } from '../../core/protocol';
import type { FileFailure, FileInfo, RoomEvent, TargetProgress } from '../../core/session';

export type Role = 'host' | 'member';

/** A member as the host sees them. */
export interface Peer {
  peerId: number;
  name: string;
  /** Place at the table, which also gives the colour; kept while disconnected. */
  seat: number;
  status: 'pairing' | 'waiting' | 'approved';
  /** The pictures to compare, while `waiting`. */
  sas: readonly string[];
  inviteId: string | null;
  online: boolean;
}

/** A file this device sends. */
export interface OutgoingFile {
  info: FileInfo;
  /** Chunks broadcast so far. */
  sent: number;
  targets: ReadonlyMap<number, TargetProgress>;
  /** When sending starts without those who have not answered; `null`: not counting down. */
  startsAt: number | null;
  /** The page was reloaded: the user has to pick the file again. */
  needsSource: boolean;
  stopped: boolean;
}

/** A file offered to this device. */
export interface IncomingFile {
  info: FileInfo;
  from: number;
  received: number;
  state: 'offered' | 'receiving' | 'received';
  /** Handed to the browser or the share sheet, which do not say what became of it. */
  saved: boolean;
}

export interface Invite extends InviteLink {
  name: string;
}

export type Notice =
  | { kind: 'pin_wrong' | 'pin_exhausted' | 'reconnected' }
  | { kind: 'refused'; name: string; code: ErrorCode }
  | { kind: 'failed'; name: string; reason: FileFailure }
  | { kind: 'relay'; code: ErrorCode };

/** Why the room is over for this device. */
export type RoomEnd =
  | { kind: 'closed'; reason: Extract<RoomEvent, { type: 'room_closed' }>['reason'] }
  | { kind: 'refused'; code: ErrorCode }
  | { kind: 'rejected' | 'kicked' | 'wrong_code' }
  /** Host only: the room closed because nobody entered it. */
  | { kind: 'nobody_came' }
  /** The seat was given up, or the room closed, while this device was away. */
  | { kind: 'away' };

export interface RoomState {
  roomCode: string;
  role: Role;
  /** Host only. */
  code: SharedCode | null;
  limits: Limits | null;
  connected: boolean;
  /** Was in the room before: a lost connection is worth a warning. */
  joined: boolean;
  locked: boolean;
  invites: readonly Invite[];
  peers: readonly Peer[];
  /** Member only: how far joining has come. */
  approval: Peer['status'];
  sas: readonly string[];
  /** Member only: when the room closes unless the host returns. */
  hostAwayUntil: number | null;
  /** Host only: when the room closes unless somebody enters; `null` once anybody has. */
  idleUntil: number | null;
  outgoing: ReadonlyMap<FileId, OutgoingFile>;
  incoming: ReadonlyMap<FileId, IncomingFile>;
  notices: readonly (Notice & { id: number })[];
  end: RoomEnd | null;
}

interface Opened {
  roomCode: string;
  role: Role;
  code?: SharedCode | null;
  limits?: Limits | null;
  /** Back after a reload: approved before. */
  resumed?: boolean;
}

export function openRoom({ roomCode, role, code, limits, resumed }: Opened): RoomState {
  return {
    roomCode,
    role,
    code: code ?? null,
    limits: limits ?? null,
    connected: false,
    joined: false,
    locked: false,
    invites: [],
    peers: [],
    approval: resumed === true ? 'approved' : 'pairing',
    sas: [],
    hostAwayUntil: null,
    idleUntil: null,
    outgoing: new Map(),
    incoming: new Map(),
    notices: [],
    end: null,
  };
}
