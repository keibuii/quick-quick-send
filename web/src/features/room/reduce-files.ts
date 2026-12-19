import type { FileId } from '../../core/protocol';
import type { FileEvent } from '../../core/session';
import { withNotice } from './with-notice';
import type { IncomingFile, OutgoingFile, RoomState } from './state';

export function reduceFiles(state: RoomState, event: FileEvent, now: number): RoomState {
  switch (event.type) {
    case 'file_offered': {
      const { file: info, from } = event;
      const offered: IncomingFile = {
        info,
        from,
        received: 0,
        state: 'offered',
        saved: 'unsaved',
      };
      return { ...state, incoming: new Map(state.incoming).set(info.fileId, offered) };
    }
    case 'receive_progress':
      return changeIncoming(state, event.fileId, { received: event.received, state: 'receiving' });
    case 'file_received':
      return changeIncoming(state, event.fileId, { state: 'received' });
    case 'file_announced':
      return addOutgoing(state, {
        ...newOutgoing,
        info: event.file,
        targets: asked(event.targets),
      });
    case 'file_needs_source':
      return addOutgoing(state, { ...newOutgoing, info: event.file, needsSource: true });
    case 'send_waiting':
      return changeOutgoing(state, event.fileId, { startsAt: now + event.startsInMs });
    case 'send_progress': {
      const started = event.sent > 0 ? { startsAt: null } : {};
      const change = { sent: event.sent, targets: event.targets, needsSource: false, ...started };
      return changeOutgoing(state, event.fileId, change);
    }
    case 'file_refused':
      return withNotice(state, { kind: 'refused', name: event.name, code: event.code });
    case 'file_failed': {
      const name = nameOf(state, event.fileId);
      const stopped = withoutIncoming(state, event.fileId);
      return withNotice(changeOutgoing(stopped, event.fileId, { stopped: true }), {
        kind: 'failed',
        name,
        reason: event.reason,
      });
    }
    case 'file_cancelled':
      // For a file of ours, `send_progress` says which target gave up.
      return withoutIncoming(state, event.fileId);
  }
}

export function changeIncoming(
  state: RoomState,
  fileId: FileId,
  change: Partial<IncomingFile>,
): RoomState {
  return { ...state, incoming: changed(state.incoming, fileId, change) };
}

export function withoutIncoming(state: RoomState, fileId: FileId): RoomState {
  const incoming = new Map(state.incoming);
  return incoming.delete(fileId) ? { ...state, incoming } : state;
}

export function changeOutgoing(
  state: RoomState,
  fileId: FileId,
  change: Partial<OutgoingFile>,
): RoomState {
  return { ...state, outgoing: changed(state.outgoing, fileId, change) };
}

const newOutgoing = {
  sent: 0,
  targets: new Map<number, never>(),
  startsAt: null,
  needsSource: false,
  stopped: false,
};

function addOutgoing(state: RoomState, file: OutgoingFile): RoomState {
  return { ...state, outgoing: new Map(state.outgoing).set(file.info.fileId, file) };
}

function asked(targets: readonly number[]): OutgoingFile['targets'] {
  return new Map(targets.map((peerId) => [peerId, { state: 'pending', acked: 0 }]));
}

function nameOf(state: RoomState, fileId: FileId): string {
  return (state.outgoing.get(fileId) ?? state.incoming.get(fileId))?.info.name ?? '';
}

/** A copy with one entry changed, or the same map if there is no such entry. */
function changed<T>(
  map: ReadonlyMap<FileId, T>,
  fileId: FileId,
  change: Partial<T>,
): ReadonlyMap<FileId, T> {
  const entry = map.get(fileId);
  return entry === undefined ? map : new Map(map).set(fileId, { ...entry, ...change });
}
