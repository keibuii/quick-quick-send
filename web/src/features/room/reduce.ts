// Applies one worker event to the room. Pure: the clock comes in as `now`.

import type { ErrorCode } from '../../core/protocol';
import type { RoomEvent } from '../../core/session';
import { withNotice } from './with-notice';
import { reduceFiles } from './reduce-files';
import { reducePeers } from './reduce-peers';
import type { RoomEnd, RoomState } from './state';

export function reduce(state: RoomState, event: RoomEvent, now: number): RoomState {
  switch (event.type) {
    case 'connection':
      return { ...state, connected: state.connected && event.state === 'connected' };
    case 'joined':
      // `host_away` follows if the host is not there.
      return {
        ...(event.reconnect ? withReconnected(state) : state),
        connected: true,
        joined: true,
        limits: event.limits,
        hostAwayUntil: null,
        idleUntil: event.idleSecondsLeft === undefined ? null : now + event.idleSecondsLeft * 1000,
      };
    case 'join_refused':
      // With `retryAfter` the worker tries again by itself.
      return event.retryAfter === undefined ? ended(state, refusal(state, event.code, now)) : state;
    case 'room_closed':
      return event.reason === 'expired' && state.idleUntil !== null
        ? ended(state, { kind: 'nobody_came' })
        : ended(state, { kind: 'closed', reason: event.reason });
    case 'relay_error':
      return withNotice(state, { kind: 'relay', code: event.code });
    case 'paired':
      return { ...state, approval: 'waiting', sas: event.sas };
    case 'approved':
      return { ...state, approval: 'approved', sas: [] };
    case 'rejected':
      return ended(state, { kind: 'rejected' });
    case 'pairing_failed':
      return ended(state, { kind: 'wrong_code' });
    case 'kicked':
      return ended(state, { kind: event.reason === 'pairing_failed' ? 'wrong_code' : 'kicked' });
    case 'host_away':
      return { ...state, hostAwayUntil: now + event.graceSeconds * 1000 };
    case 'host_back':
      return { ...state, hostAwayUntil: null };
    case 'peer_joined':
    case 'peer_paired':
    case 'peer_pairing_failed':
    case 'peer_approved':
    case 'peer_reconnected':
    case 'peer_left':
      return reducePeers(state, event);
    case 'file_offered':
    case 'receive_progress':
    case 'file_received':
    case 'file_announced':
    case 'file_refused':
    case 'send_waiting':
    case 'send_progress':
    case 'file_needs_source':
    case 'file_failed':
    case 'file_cancelled':
      return reduceFiles(state, event, now);
  }
}

/** Says so once, however often the connection came and went. */
function withReconnected(state: RoomState): RoomState {
  const notices = state.notices.filter((n) => n.kind !== 'reconnected');
  return withNotice({ ...state, notices }, { kind: 'reconnected' });
}

/** For a device that was in the room, the relay no longer knowing it means it was away too long, or the relay restarted. */
function refusal(state: RoomState, code: ErrorCode, now: number): RoomEnd {
  const wasInside = state.joined || state.approval === 'approved';
  if (code !== 'PROTOCOL_VIOLATION' || !wasInside) {
    return { kind: 'refused', code };
  }
  const nobodyCame = state.idleUntil !== null && state.idleUntil <= now;
  return { kind: nobodyCame ? 'nobody_came' : 'away' };
}

/** The first reason counts: what follows is only the room shutting down. */
function ended(state: RoomState, end: RoomEnd): RoomState {
  return { ...state, connected: false, end: state.end ?? end };
}
