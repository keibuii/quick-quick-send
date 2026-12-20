import type { FileId } from '../../core/protocol';
import type { FileInfo, RoomEvent } from '../../core/session';
import { reduce } from './reduce';
import { openRoom, type RoomState } from './state';

export const LIMITS = {
  mode: 'normal',
  max_file_size: 1000,
  max_files_per_room: 4,
  max_room_upload: 2000,
  max_receivers: 5,
  chunk_size: 10,
  idle_ttl_seconds: 900,
  disconnect_grace_seconds: 600,
} as const;

/** Short ids read better in tests than the 128-bit ones on the wire. */
export const id = (name: string) => name as FileId;

export function file(name: string, size = 100): FileInfo {
  const totalChunks = Math.ceil(size / LIMITS.chunk_size);
  return {
    fileId: id(name),
    name: `${name}.jpg`,
    size,
    mime: 'image/jpeg',
    lastModified: 0,
    totalChunks,
  };
}

export const hostRoom = (): RoomState => openRoom({ roomCode: '4821', role: 'host' });
export const memberRoom = (): RoomState => openRoom({ roomCode: '4821', role: 'member' });

export function after(state: RoomState, ...events: RoomEvent[]): RoomState {
  return events.reduce((s, event) => reduce(s, event, 1000), state);
}

export function peerJoined(peerId: number, deviceName = 'iPhone'): RoomEvent {
  return { type: 'peer_joined', peerId, deviceName, inviteId: null };
}

type Target = [
  peerId: number,
  state: 'pending' | 'receiving' | 'verified' | 'rejected',
  acked: number,
];

export function sendProgressEvent(name: string, sent: number, ...targets: Target[]): RoomEvent {
  return {
    type: 'send_progress',
    fileId: id(name),
    sent,
    targets: new Map(targets.map(([id, state, acked]) => [id, { state, acked }])),
  };
}
