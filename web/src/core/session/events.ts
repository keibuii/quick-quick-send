// What a room session reports to the UI. Plain data: it crosses the
// worker boundary as is.

import type { ErrorCode, Limits, SendPolicy } from '../protocol';
import type { ConnectionState } from '../transport';
import type { FileEvent } from './file-events';
import type { PairingError } from './pairing';

export type RoomEvent =
  | FileEvent
  | { type: 'connection'; state: ConnectionState; retryInMs?: number }
  | {
      type: 'joined';
      peerId: number;
      limits: Limits;
      sendPolicy: SendPolicy;
      reconnect: boolean;
      /** Host only: until the room closes, while nobody has entered it. */
      idleSecondsLeft?: number;
    }
  /** The relay would not let us in (room full, locked, invite used, quota...). */
  | { type: 'join_refused'; code: ErrorCode; message: string; retryAfter?: number }
  | { type: 'room_closed'; reason: 'host_left' | 'expired' | 'quota' | 'closed_by_host' }
  | { type: 'relay_error'; code: ErrorCode; message: string; retryAfter?: number }
  // Host side.
  | { type: 'peer_joined'; peerId: number; deviceName: string; inviteId: string | null }
  /** Pairing done: show `sas` next to the name and let the host approve. */
  | {
      type: 'peer_paired';
      peerId: number;
      deviceName: string;
      inviteId: string | null;
      sas: string[];
    }
  | { type: 'peer_pairing_failed'; peerId: number; reason: PairingError }
  | { type: 'peer_approved'; peerId: number }
  | { type: 'peer_reconnected'; peerId: number }
  | {
      type: 'peer_left';
      peerId: number;
      reason: 'left' | 'disconnected' | 'kicked';
      graceSeconds: number;
    }
  // Member side.
  /** Show `sas` big and wait for the host. */
  | { type: 'paired'; sas: string[] }
  | { type: 'pairing_failed'; reason: PairingError }
  /** The room closes in `graceSeconds` unless the host is back by then. */
  | { type: 'host_away'; graceSeconds: number }
  /** Also true after every `joined` that no `host_away` follows. */
  | { type: 'host_back' }
  | { type: 'approved' }
  | { type: 'rejected' }
  | { type: 'kicked'; reason?: string };
