import { readFile } from 'node:fs/promises';

import { beforeAll, describe, expect, it } from 'vitest';

import { utf8 } from '../../lib/bytes';
import { loadPake, memberPakePayload, PAKE_MODE, parseMemberPakePayload, startPake } from './pake';
import {
  derivePairKeys,
  keyConfirm,
  pairingContext,
  transcript,
  verifyKeyConfirm,
} from './pairing';
import { generateInviteId, generatePin, generateSecret } from './random';
import { sasEmoji } from './sas';

beforeAll(async () => {
  await loadPake(await readFile(new URL('./wasm/qqs_crypto_wasm_bg.wasm', import.meta.url)));
});

function exchange(hostPassword: Uint8Array, memberPassword: Uint8Array) {
  const host = startPake('host', hostPassword);
  const member = startPake('member', memberPassword);
  return {
    host,
    member,
    hostKey: host.finish(member.message),
    memberKey: member.finish(host.message),
  };
}

describe('SPAKE2', () => {
  it('gives both sides the same key for the same PIN', () => {
    const { hostKey, memberKey } = exchange(utf8('482193'), utf8('482193'));
    expect(hostKey.ok && memberKey.ok).toBe(true);
    expect(hostKey).toEqual(memberKey);
  });

  it('gives different keys for a wrong PIN', () => {
    const { hostKey, memberKey } = exchange(utf8('482193'), utf8('482194'));
    expect(hostKey.ok && memberKey.ok).toBe(true);
    expect(hostKey).not.toEqual(memberKey);
  });

  it('rejects garbage and a second finish', () => {
    const host = startPake('host', utf8('1'));
    expect(host.finish(new Uint8Array(5))).toEqual({ ok: false, error: 'bad_message' });
    expect(host.finish(new Uint8Array(33))).toEqual({ ok: false, error: 'bad_message' });
  });

  it('pairs end to end: same SAS, KEY_CONFIRM checks both ways', async () => {
    const secret = generateSecret();
    const { host, member, hostKey, memberKey } = exchange(secret, secret);
    if (!hostKey.ok || !memberKey.ok) {
      throw new Error('SPAKE2 failed');
    }
    const memberPayload = memberPakePayload(PAKE_MODE.roomSecret, member.message);
    expect(parseMemberPakePayload(memberPayload)?.mode).toBe(PAKE_MODE.roomSecret);

    const context = pairingContext('4821', 2, '');
    const [hostKeys, memberKeys] = await Promise.all([
      derivePairKeys(hostKey.value, context),
      derivePairKeys(memberKey.value, context),
    ]);
    expect(sasEmoji(hostKeys.sasSeed)).toEqual(sasEmoji(memberKeys.sasSeed));

    const hash = await transcript(context, host.message, memberPayload);
    const fromMember = await keyConfirm(memberKeys.confirmMember, hash);
    expect(await verifyKeyConfirm(hostKeys.confirmMember, hash, fromMember)).toBe(true);
  });
});

describe('PAKE_MSG payload', () => {
  it('refuses unknown modes and bad lengths', () => {
    const message = new Uint8Array(33);
    expect(parseMemberPakePayload(memberPakePayload(PAKE_MODE.pin, message))).not.toBeNull();
    expect(parseMemberPakePayload(Uint8Array.of(0x04, ...message))).toBeNull();
    expect(parseMemberPakePayload(Uint8Array.of(0x01, ...message, 0))).toBeNull();
  });
});

describe('pairing secrets', () => {
  it('have the spec formats', () => {
    for (let i = 0; i < 200; i += 1) {
      expect(generatePin()).toMatch(/^\d{6}$/);
    }
    expect(generateSecret()).toHaveLength(16);
    expect(generateInviteId()).toMatch(/^[A-Za-z0-9_-]{8}$/);
  });
});
