// Applies one worker event to the room. Pure: the clock comes in as `now`.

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
        ...state,
        connected: true,
        joined: true,
        limits: event.limits,
        hostAwayUntil: null,
      };
    case 'join_refused':
      // With `retryAfter` the worker tries again by itself.
      return event.retryAfter === undefined
        ? ended(state, { kind: 'refused', code: event.code })
        : state;
    case 'room_closed':
      return ended(state, { kind: 'closed', reason: event.reason });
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

/** The first reason counts: what follows is only the room shutting down. */
function ended(state: RoomState, end: RoomEnd): RoomState {
  return { ...state, connected: false, end: state.end ?? end };
}
