import { describe, expect, it } from 'vitest';

import { reduce } from './reduce';
import { after, file, hostRoom, LIMITS, memberRoom, peerJoined, id } from './room.fixture';
import { openRoom } from './state';

describe('members at the table', () => {
  it('numbers devices that share a name', () => {
    const room = after(hostRoom(), peerJoined(2), peerJoined(3), peerJoined(4, 'Lan'));
    expect(room.peers.map((p) => p.name)).toEqual(['iPhone', 'iPhone 2', 'Lan']);
  });

  it('keeps the seat and name of someone who pairs again', () => {
    const room = after(hostRoom(), peerJoined(2), peerJoined(3), peerJoined(2));
    expect(room.peers.map((p) => [p.peerId, p.name, p.seat])).toEqual([
      [2, 'iPhone', 0],
      [3, 'iPhone 2', 1],
    ]);
  });

  it('gives a freed seat to the next one', () => {
    const left = { type: 'peer_left', peerId: 2, reason: 'left', graceSeconds: 0 } as const;
    const room = after(hostRoom(), peerJoined(2), peerJoined(3), left, peerJoined(4));
    expect(room.peers.map((p) => [p.peerId, p.seat])).toEqual([
      [4, 0],
      [3, 1],
    ]);
  });

  it('keeps the seat of someone who only lost the connection', () => {
    const away = { type: 'peer_left', peerId: 2, reason: 'disconnected', graceSeconds: 600 };
    const room = after(hostRoom(), peerJoined(2), away as never);
    expect(room.peers[0]?.online).toBe(false);
    expect(after(room, { type: 'peer_reconnected', peerId: 2 }).peers[0]?.online).toBe(true);
  });

  it('shows the pictures until the host has decided', () => {
    const sas = ['🐼', '🌵', '🎩', '🍓'];
    const common = { peerId: 2, deviceName: 'Lan', inviteId: null };
    const waiting = after(hostRoom(), peerJoined(2), { type: 'peer_paired', ...common, sas });
    expect(waiting.peers[0]).toMatchObject({ status: 'waiting', sas });
    const approved = after(waiting, { type: 'peer_approved', peerId: 2 });
    expect(approved.peers[0]).toMatchObject({ status: 'approved', sas: [] });
  });

  it('uses up the invite of an approved member', () => {
    const invites = [{ inviteId: 'a', secret: 's', name: 'Hà' }];
    const joined = { type: 'peer_joined', peerId: 2, deviceName: 'Hà', inviteId: 'a' } as const;
    const room = after({ ...hostRoom(), invites }, joined, { type: 'peer_approved', peerId: 2 });
    expect(room.invites).toEqual([]);
  });

  it('tells the host about a wrong PIN and removes the guesser', () => {
    const failed = { type: 'peer_pairing_failed', peerId: 2, reason: 'confirm_failed' } as const;
    const room = after(hostRoom(), peerJoined(2), failed);
    expect(room.peers).toEqual([]);
    expect(room.notices.map((n) => n.kind)).toEqual(['pin_wrong']);
  });
});

describe('a member', () => {
  it('counts down while the host is away', () => {
    const away = after(memberRoom(), { type: 'host_away', graceSeconds: 600 });
    expect(away.hostAwayUntil).toBe(601_000);
    expect(after(away, { type: 'host_back' }).hostAwayUntil).toBeNull();
  });

  it('is back in the room only after joining again', () => {
    const joined = {
      type: 'joined',
      peerId: 2,
      limits: LIMITS,
      sendPolicy: 'host_and_members',
      reconnect: false,
    } as const;
    const room = after(memberRoom(), joined);
    const lost = after(room, { type: 'connection', state: 'waiting' });
    expect([room.connected, lost.connected, lost.joined]).toEqual([true, false, true]);
    expect(after(lost, { type: 'connection', state: 'connected' }).connected).toBe(false);
    expect(after(lost, joined).connected).toBe(true);
  });

  it('keeps the first reason when the room ends', () => {
    const room = after(
      memberRoom(),
      { type: 'pairing_failed', reason: 'confirm_failed' },
      { type: 'kicked', reason: 'pairing_failed' },
      { type: 'room_closed', reason: 'host_left' },
    );
    expect(room.end).toEqual({ kind: 'wrong_code' });
  });

  it('says once that the connection is back', () => {
    const joined = (reconnect: boolean) =>
      ({ type: 'joined', peerId: 1, limits: LIMITS, sendPolicy: 'host_only', reconnect }) as const;
    const first = after(hostRoom(), joined(false));
    expect(first.notices).toEqual([]);
    const lost = { type: 'connection', state: 'waiting' } as const;
    const back = after(first, lost, joined(true), lost, joined(true));
    expect(back.connected).toBe(true);
    expect(back.notices.map((n) => n.kind)).toEqual(['reconnected']);
  });

  describe('that closes while somebody is away or awaited', () => {
    const joined = {
      type: 'joined',
      peerId: 1,
      limits: LIMITS,
      sendPolicy: 'host_and_members',
      reconnect: false,
    } as const;
    const refused = { type: 'join_refused', code: 'PROTOCOL_VIOLATION', message: '' } as const;
    const waiting = after(hostRoom(), { ...joined, idleSecondsLeft: 900 });

    it('waits for somebody to enter only until the first one does', () => {
      expect(waiting.idleUntil).toBe(901_000);
      expect(after(waiting, peerJoined(2)).idleUntil).toBeNull();
      expect(after(waiting, joined).idleUntil).toBeNull();
    });

    it('tells a room nobody entered from one that lived its time', () => {
      const expired = { type: 'room_closed', reason: 'expired' } as const;
      expect(after(waiting, expired).end).toEqual({ kind: 'nobody_came' });
      expect(after(waiting, peerJoined(2), expired).end).toEqual({
        kind: 'closed',
        reason: 'expired',
      });
    });

    it('knows why it cannot go back', () => {
      expect(after(waiting, refused).end).toEqual({ kind: 'away' });
      expect(reduce(waiting, refused, 901_000).end).toEqual({ kind: 'nobody_came' });
      const resumed = openRoom({ roomCode: '4821', role: 'member', resumed: true });
      expect(after(resumed, refused).end).toEqual({ kind: 'away' });
      expect(after(memberRoom(), refused).end).toEqual({
        kind: 'refused',
        code: 'PROTOCOL_VIOLATION',
      });
    });
  });

  it('keeps trying when the relay only asks to wait', () => {
    const busy = { type: 'join_refused', code: 'SERVER_BUSY', message: '' } as const;
    expect(after(memberRoom(), { ...busy, retryAfter: 5 }).end).toBeNull();
    expect(after(memberRoom(), busy).end).toEqual({ kind: 'refused', code: 'SERVER_BUSY' });
  });
});

describe('files', () => {
  it('names a file that failed and drops it', () => {
    const room = after(
      memberRoom(),
      { type: 'file_offered', from: 1, file: file('a') },
      { type: 'file_failed', fileId: id('a'), reason: 'hash_mismatch' },
    );
    expect(room.incoming.size).toBe(0);
    expect(room.notices).toMatchObject([
      { kind: 'failed', name: 'a.jpg', reason: 'hash_mismatch' },
    ]);
  });

  it('shows at most three notices', () => {
    const refused = {
      type: 'file_refused',
      name: 'x',
      code: 'TOO_MANY_FILES',
      message: '',
    } as const;
    const room = after(hostRoom(), refused, refused, refused, refused);
    expect(room.notices.map((n) => n.id)).toEqual([2, 3, 4]);
  });

  it('stops the countdown once sending has begun', () => {
    const waiting = after(
      hostRoom(),
      { type: 'file_announced', file: file('a'), targets: [2] },
      { type: 'send_waiting', fileId: id('a'), startsInMs: 30_000 },
    );
    expect(waiting.outgoing.get(id('a'))?.startsAt).toBe(31_000);
    const sending = after(waiting, {
      type: 'send_progress',
      fileId: id('a'),
      sent: 1,
      targets: new Map(),
    });
    expect(sending.outgoing.get(id('a'))?.startsAt).toBeNull();
  });
});
