import { readFile } from 'node:fs/promises';

import { beforeAll, describe, expect, it } from 'vitest';

import { utf8 } from '../../lib/bytes';
import {
  generateSecret,
  loadPake,
  openManifest,
  PAKE_MODE,
  sealManifest,
  type PakeMode,
} from '../crypto';
import type { Message } from '../protocol';
import type { RoomEvent } from './events';
import { HostPeers } from './host-peers';
import { HOST_PEER_ID, MemberLink } from './member-link';

beforeAll(async () => {
  const wasm = new URL('../crypto/wasm/qqs_crypto_wasm_bg.wasm', import.meta.url);
  await loadPake(await readFile(wasm));
});

const ROOM = '4821';
const MEMBER = 2;
const PIN = '482193';
const INVITE = 'q3Xk_92A';
const inviteSecret = generateSecret();

/** Host and one member wired back to back, as the relay would route them. */
function room(member: { mode: PakeMode; password: Uint8Array; inviteId?: string }) {
  const hostEvents: RoomEvent[] = [];
  const memberEvents: RoomEvent[] = [];
  const hostSent: { to: number; message: Message }[] = [];
  let link: MemberLink | null = null;
  let approvalLost = false;

  const host = new HostPeers({
    roomCode: ROOM,
    secrets: {
      pin: PIN,
      roomSecret: generateSecret(),
      sharedCodeEnabled: true,
      inviteSecret: (id) => (id === INVITE ? inviteSecret : undefined),
    },
    emit: (e) => hostEvents.push(e),
    send: async (to, message) => {
      hostSent.push({ to, message });
      if (to !== MEMBER || link === null) return;
      if (message.type === 'PAKE_MSG') await link.onPakeMsg(HOST_PEER_ID, message.body.raw);
      if (message.type === 'KEY_CONFIRM') await link.onKeyConfirm(HOST_PEER_ID, message.body.mac);
      if (message.type === 'PEER_APPROVE') {
        if (!approvalLost) link.onApprove(message.body.approved);
        approvalLost = false;
      }
    },
  });
  link = new MemberLink({
    roomCode: ROOM,
    inviteId: member.inviteId ?? null,
    mode: member.mode,
    password: new Uint8Array(member.password),
    emit: (e) => memberEvents.push(e),
    send: async (to, message) => {
      expect(to).toBe(HOST_PEER_ID);
      if (message.type === 'PAKE_MSG') await host.onPakeMsg(MEMBER, message.body.raw);
      if (message.type === 'KEY_CONFIRM') await host.onKeyConfirm(MEMBER, message.body.mac);
    },
  });
  const join = async () => {
    const body = { peer_id: MEMBER, device_name: 'Lan', reconnect: false };
    await host.onPeerJoined(
      member.inviteId === undefined ? body : { ...body, invite_id: member.inviteId },
    );
    await link.start(MEMBER);
  };
  const loseNextApproval = () => {
    approvalLost = true;
  };
  return { host, link, join, hostEvents, memberEvents, hostSent, loseNextApproval };
}

function sasOf(events: RoomEvent[]): string[] | undefined {
  for (const e of events) {
    if (e.type === 'paired' || e.type === 'peer_paired') return e.sas;
  }
  return undefined;
}

describe('host and member pairing', () => {
  it('pairs with the PIN, shows the same SAS, and shares a key after approval', async () => {
    const r = room({ mode: PAKE_MODE.pin, password: utf8(PIN) });
    await r.join();
    expect(r.hostEvents.map((e) => e.type)).toEqual(['peer_joined', 'peer_paired']);
    expect(sasOf(r.hostEvents)).toEqual(sasOf(r.memberEvents));
    expect(r.link.linkState).toBe('waiting_approval');
    expect(r.host.pairKeyOf(MEMBER)).toBeUndefined();

    await r.host.approve(MEMBER, true);
    expect(r.memberEvents.at(-1)).toEqual({ type: 'approved' });
    expect(r.host.approvedPeers()).toEqual([MEMBER]);

    const hostKey = r.host.pairKeyOf(MEMBER);
    const memberKey = r.link.hostPairKey();
    if (hostKey === undefined || memberKey === undefined) throw new Error('no pair key');
    const direction = { owner: HOST_PEER_ID, target: MEMBER };
    const sealed = await sealManifest(hostKey, direction, utf8('hello'));
    expect((await openManifest(memberKey, direction, sealed)).ok).toBe(true);
  });

  it('pairs with a personal invite', async () => {
    const r = room({ mode: PAKE_MODE.invite, password: inviteSecret, inviteId: INVITE });
    await r.join();
    expect(r.hostEvents.at(-1)).toMatchObject({ type: 'peer_paired', inviteId: INVITE });
  });

  it('tells the member a wrong PIN and never confirms', async () => {
    const r = room({ mode: PAKE_MODE.pin, password: utf8('000000') });
    await r.join();
    expect(r.memberEvents).toEqual([{ type: 'pairing_failed', reason: 'confirm_failed' }]);
    expect(r.hostEvents.map((e) => e.type)).toEqual(['peer_joined']);
  });

  it('sends away a member claiming an unknown invite', async () => {
    const r = room({ mode: PAKE_MODE.invite, password: inviteSecret, inviteId: 'nope' });
    await r.join();
    expect(r.hostEvents.at(-1)).toEqual({
      type: 'peer_pairing_failed',
      peerId: MEMBER,
      reason: 'unknown_invite',
    });
    expect(r.hostSent).toEqual([
      {
        to: MEMBER,
        message: { type: 'KICK', body: { peer_id: MEMBER, reason: 'pairing_failed' } },
      },
    ]);
  });

  it('rejects: the member hears it and the host forgets them', async () => {
    const r = room({ mode: PAKE_MODE.pin, password: utf8(PIN) });
    await r.join();
    await r.host.approve(MEMBER, false);
    expect(r.memberEvents.at(-1)).toEqual({ type: 'rejected' });
    expect(r.host.approvedPeers()).toEqual([]);
  });

  it('keeps an approved member through a reconnect without pairing again', async () => {
    const r = room({ mode: PAKE_MODE.pin, password: utf8(PIN) });
    await r.join();
    await r.host.approve(MEMBER, true);
    r.host.onPeerLeft({ peer_id: MEMBER, reason: 'disconnected', grace_seconds: 60 });
    expect(r.host.approvedPeers()).toEqual([]);
    await r.host.onPeerJoined({ peer_id: MEMBER, device_name: 'Lan', reconnect: true });
    expect(r.hostEvents.at(-1)).toEqual({ type: 'peer_reconnected', peerId: MEMBER });
    expect(r.host.pairKeyOf(MEMBER)).toBeDefined();
  });

  it('never approves a member just because it reconnected', async () => {
    const r = room({ mode: PAKE_MODE.pin, password: utf8(PIN) });
    await r.join();
    r.host.onPeerLeft({ peer_id: MEMBER, reason: 'disconnected', grace_seconds: 60 });
    await r.host.onPeerJoined({ peer_id: MEMBER, device_name: 'Lan', reconnect: true });
    expect(r.host.pairKeyOf(MEMBER)).toBeUndefined();
    expect(r.host.approvedPeers()).toEqual([]);

    // Both ends pair again; only then can the host approve.
    await r.link.start(MEMBER);
    expect(r.link.linkState).toBe('waiting_approval');
    await r.host.approve(MEMBER, true);
    expect(r.link.linkState).toBe('approved');
  });

  it('repeats an approval the member lost while disconnected', async () => {
    const r = room({ mode: PAKE_MODE.pin, password: utf8(PIN) });
    await r.join();
    r.loseNextApproval();
    await r.host.approve(MEMBER, true);
    expect(r.link.linkState).toBe('waiting_approval');
    r.host.onPeerLeft({ peer_id: MEMBER, reason: 'disconnected', grace_seconds: 60 });
    await r.host.onPeerJoined({ peer_id: MEMBER, device_name: 'Lan', reconnect: true });
    expect(r.link.linkState).toBe('approved');
    expect(r.link.hostPairKey()).toBeDefined();
  });
});
