import { readFile } from 'node:fs/promises';

import { beforeAll, describe, expect, it } from 'vitest';

import { utf8, type Bytes } from '../../lib/bytes';
import {
  generateSecret,
  loadPake,
  openManifest,
  PAKE_MODE,
  sealManifest,
  type PakeMode,
} from '../crypto';
import type { Message } from '../protocol';
import { HostPairing, MemberPairing, type HostSecrets } from './pairing';

beforeAll(async () => {
  const wasm = new URL('../crypto/wasm/qqs_crypto_wasm_bg.wasm', import.meta.url);
  await loadPake(await readFile(wasm));
});

const ROOM = '4821';
const MEMBER = 3;
const INVITE = 'q3Xk_92A';
const inviteSecret = generateSecret();

function secrets(overrides: Partial<HostSecrets> = {}): HostSecrets {
  return {
    pin: '482193',
    roomSecret: generateSecret(),
    sharedCodeEnabled: true,
    inviteSecret: (id) => (id === INVITE ? inviteSecret : undefined),
    takePinGuess: () => true,
    returnPinGuess: () => undefined,
    ...overrides,
  };
}

function bytesOf(message: Message | undefined): Bytes {
  if (message?.type === 'PAKE_MSG') return message.body.raw;
  if (message?.type === 'KEY_CONFIRM') return message.body.mac;
  throw new Error(`unexpected ${String(message?.type)}`);
}

/** Runs the whole exchange; returns what each side ended with. */
async function pair(
  hostSecrets: HostSecrets,
  mode: PakeMode,
  password: Bytes,
  inviteId: string | null = null,
) {
  const peer = { roomCode: ROOM, peerId: MEMBER, inviteId };
  const host = new HostPairing(peer, hostSecrets);
  const member = new MemberPairing(peer, mode, password);

  const committed = await host.onPakeMsg(bytesOf(member.start()));
  if (!committed.ok) return { hostError: committed.error };
  const spake2Member = await member.onPakeMsg(bytesOf(committed.value[0]));
  if (!spake2Member.ok || spake2Member.value === null) throw new Error('no SPAKE2 message');
  const replies = await host.onPakeMsg(bytesOf(spake2Member.value));
  if (!replies.ok) return { hostError: replies.error };
  const [hostPake, hostConfirm] = replies.value;
  expect((await member.onPakeMsg(bytesOf(hostPake))).ok).toBe(true);
  const memberSide = await member.onKeyConfirm(bytesOf(hostConfirm));
  if (!memberSide.ok) return { memberError: memberSide.error };
  const hostSide = await host.onKeyConfirm(bytesOf(memberSide.value.reply));
  if (!hostSide.ok) return { hostError: hostSide.error };
  return { host: hostSide.value, member: memberSide.value.paired };
}

describe('pairing', () => {
  it('pairs with the PIN: same SAS, a pair key both can use', async () => {
    const result = await pair(secrets(), PAKE_MODE.pin, utf8('482193'));
    if (!result.host) throw new Error(JSON.stringify(result));
    expect(result.host.sas).toEqual(result.member.sas);
    expect(result.host.sas).toHaveLength(4);
    expect(result.host.mode).toBe(PAKE_MODE.pin);

    const direction = { owner: 1, target: MEMBER };
    const sealed = await sealManifest(result.host.pairKey, direction, utf8('{"files":[]}'));
    const opened = await openManifest(result.member.pairKey, direction, sealed);
    expect(opened.ok).toBe(true);
  });

  it('pairs with the QR secret and with a personal invite', async () => {
    const hostSecrets = secrets();
    const qr = await pair(hostSecrets, PAKE_MODE.roomSecret, hostSecrets.roomSecret);
    expect(qr.host?.sas).toEqual(qr.member?.sas);
    const invite = await pair(hostSecrets, PAKE_MODE.invite, inviteSecret, INVITE);
    expect(invite.host?.sas).toEqual(invite.member?.sas);
  });

  it('lets the member notice a wrong PIN before sending anything secret', async () => {
    expect(await pair(secrets(), PAKE_MODE.pin, utf8('482194'))).toEqual({
      memberError: 'confirm_failed',
    });
  });

  it('refuses modes the host does not allow', async () => {
    const off = secrets({ sharedCodeEnabled: false });
    expect(await pair(off, PAKE_MODE.pin, utf8('482193'))).toEqual({
      hostError: 'shared_code_disabled',
    });
    expect(await pair(secrets(), PAKE_MODE.invite, inviteSecret, 'unknown')).toEqual({
      hostError: 'unknown_invite',
    });
    // Joined with an invite, but tries the shared PIN.
    expect(await pair(secrets(), PAKE_MODE.pin, utf8('482193'), INVITE)).toEqual({
      hostError: 'bad_message',
    });
  });

  it('rejects a forged member KEY_CONFIRM and messages out of order', async () => {
    const peer = { roomCode: ROOM, peerId: MEMBER, inviteId: null };
    const host = new HostPairing(peer, secrets());
    expect(await host.onKeyConfirm(new Uint8Array(32))).toEqual({
      ok: false,
      error: 'bad_message',
    });
    const member = new MemberPairing(peer, PAKE_MODE.pin, utf8('482193'));
    const commit = await host.onPakeMsg(bytesOf(member.start()));
    const spake2 = commit.ok ? await member.onPakeMsg(bytesOf(commit.value[0])) : commit;
    if (!spake2.ok || spake2.value === null) throw new Error('no SPAKE2 message');
    expect((await host.onPakeMsg(bytesOf(spake2.value))).ok).toBe(true);
    expect(await host.onKeyConfirm(new Uint8Array(32))).toEqual({
      ok: false,
      error: 'confirm_failed',
    });
    // A second guess needs a new pairing; only the same messages may repeat.
    expect(await host.onPakeMsg(bytesOf(member.start()))).toEqual({ ok: true, value: [] });
    expect(await host.onPakeMsg(bytesOf(spake2.value))).toEqual({ ok: true, value: [] });
    const other = new MemberPairing(peer, PAKE_MODE.pin, utf8('482193'));
    const otherCommit = await new HostPairing(peer, secrets()).onPakeMsg(bytesOf(other.start()));
    const otherSpake2 = otherCommit.ok
      ? await other.onPakeMsg(bytesOf(otherCommit.value[0]))
      : null;
    if (!otherSpake2?.ok || otherSpake2.value === null) throw new Error('no SPAKE2 message');
    expect(await host.onPakeMsg(bytesOf(otherSpake2.value))).toEqual({
      ok: false,
      error: 'bad_message',
    });
  });

  it('refuses a host SPAKE2 message that is not the one committed to', async () => {
    const peer = { roomCode: ROOM, peerId: MEMBER, inviteId: null };
    const host = new HostPairing(peer, secrets());
    const member = new MemberPairing(peer, PAKE_MODE.pin, utf8('482193'));
    const commit = await host.onPakeMsg(bytesOf(member.start()));
    if (!commit.ok) throw new Error('no commitment');
    // Someone in the middle commits first, then answers with another message
    // chosen after seeing the member's.
    const chosenLater = new HostPairing(peer, secrets());
    const spake2 = await member.onPakeMsg(bytesOf(commit.value[0]));
    if (!spake2.ok || spake2.value === null) throw new Error('no SPAKE2 message');
    await chosenLater.onPakeMsg(bytesOf(member.start()));
    const replies = await chosenLater.onPakeMsg(bytesOf(spake2.value));
    if (!replies.ok) throw new Error('no reply');
    expect(await member.onPakeMsg(bytesOf(replies.value[0]))).toEqual({
      ok: false,
      error: 'bad_message',
    });
  });
});
