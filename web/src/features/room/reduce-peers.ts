import type { RoomEvent } from '../../core/session';
import { withNotice } from './with-notice';
import type { Peer, RoomState } from './state';

type PeerEvent = Extract<
  RoomEvent,
  {
    type:
      | 'peer_joined'
      | 'peer_paired'
      | 'peer_pairing_failed'
      | 'peer_approved'
      | 'peer_reconnected'
      | 'peer_left';
  }
>;

export function reducePeers(state: RoomState, event: PeerEvent): RoomState {
  const { peerId } = event;
  switch (event.type) {
    case 'peer_joined':
      return { ...state, idleUntil: null, peers: seated(state.peers, event) };
    case 'peer_paired':
      return changePeer(state, peerId, { status: 'waiting', sas: event.sas });
    case 'peer_approved':
      return withoutUsedInvite(changePeer(state, peerId, { status: 'approved', sas: [] }), peerId);
    case 'peer_reconnected':
      return changePeer(state, peerId, { online: true });
    case 'peer_left':
      return event.graceSeconds > 0
        ? changePeer(state, peerId, { online: false })
        : withoutPeer(state, peerId);
    case 'peer_pairing_failed': {
      const exhausted = event.reason === 'pin_exhausted';
      return withNotice(withoutPeer(state, peerId), {
        kind: exhausted ? 'pin_exhausted' : 'pin_wrong',
      });
    }
  }
}

export function withoutPeer(state: RoomState, peerId: number): RoomState {
  return { ...state, peers: state.peers.filter((p) => p.peerId !== peerId) };
}

function changePeer(state: RoomState, peerId: number, change: Partial<Peer>): RoomState {
  const peers = state.peers.map((p) => (p.peerId === peerId ? { ...p, ...change } : p));
  return { ...state, peers };
}

/** An invite lets one person in. */
function withoutUsedInvite(state: RoomState, peerId: number): RoomState {
  const used = state.peers.find((p) => p.peerId === peerId)?.inviteId;
  return { ...state, invites: state.invites.filter((i) => i.inviteId !== used) };
}

function seated(
  peers: readonly Peer[],
  joined: Extract<PeerEvent, { type: 'peer_joined' }>,
): readonly Peer[] {
  const { peerId, deviceName, inviteId } = joined;
  const before = peers.find((p) => p.peerId === peerId);
  const others = peers.filter((p) => p !== before);
  const peer: Peer = {
    peerId,
    name: uniqueName(
      deviceName,
      others.map((p) => p.name),
    ),
    seat: before?.seat ?? lowestFree(others.map((p) => p.seat)),
    status: 'pairing',
    sas: [],
    inviteId,
    online: true,
  };
  return [...others, peer].sort((a, b) => a.seat - b.seat);
}

function lowestFree(taken: readonly number[]): number {
  let seat = 0;
  while (taken.includes(seat)) {
    seat += 1;
  }
  return seat;
}

/** Unnamed devices share a name ("iPhone"): number them so the host can tell them apart. */
function uniqueName(name: string, taken: readonly string[]): string {
  let unique = name;
  for (let n = 2; taken.includes(unique); n += 1) {
    unique = `${name} ${String(n)}`;
  }
  return unique;
}
