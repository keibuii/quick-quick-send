import { describe, expect, it } from 'vitest';

import { toHex } from '../../lib/hex';
import { open, seal } from './aead';
import {
  derivePairKeys,
  hkdf,
  keyConfirm,
  pairingContext,
  pakeCommitment,
  transcript,
  verifyKeyConfirm,
} from './pairing';
import { SAS_EMOJI, sasEmoji, sasIndices } from './sas';
import { aesKey, hex, pairingVectors } from './vectors.fixture';

describe('pairing key schedule', () => {
  it('uses the SAS table of the spec', () => {
    expect([...SAS_EMOJI]).toEqual(pairingVectors.sas_emoji);
  });

  it.each(pairingVectors.cases)('$name', async (vector) => {
    const { expected } = vector;
    const context = pairingContext(vector.room_code, vector.peer_id, vector.invite_id);
    expect(toHex(context)).toBe(expected.context);

    const kPake = hex(vector.k_pake);
    expect(toHex(await hkdf(kPake, context, 'qqs/v1/pair-key', 32))).toBe(expected.pair_key);
    expect(toHex(await hkdf(kPake, context, 'qqs/v1/confirm/host', 32))).toBe(
      expected.confirm_host,
    );
    expect(toHex(await hkdf(kPake, context, 'qqs/v1/confirm/member', 32))).toBe(
      expected.confirm_member,
    );

    const keys = await derivePairKeys(kPake, context);
    expect(toHex(keys.sasSeed)).toBe(expected.sas_seed);
    expect(sasIndices(keys.sasSeed)).toEqual(expected.sas_indices);
    expect(sasEmoji(keys.sasSeed)).toEqual(expected.sas_emoji);

    const spake2Host = hex(vector.pake_msg_host);
    const commit = await pakeCommitment(context, spake2Host);
    expect(toHex(commit)).toBe(expected.commit);
    const messages = {
      mode: vector.mode,
      commit,
      spake2Member: hex(vector.pake_msg_member),
      spake2Host,
    };
    const hash = await transcript(context, messages);
    expect(toHex(hash)).toBe(expected.transcript);
    const fromHost = await keyConfirm(keys.confirmHost, hash);
    const fromMember = await keyConfirm(keys.confirmMember, hash);
    expect(toHex(fromHost)).toBe(expected.key_confirm_host);
    expect(toHex(fromMember)).toBe(expected.key_confirm_member);
    expect(await verifyKeyConfirm(keys.confirmHost, hash, fromHost)).toBe(true);
    expect(await verifyKeyConfirm(keys.confirmHost, hash, fromMember)).toBe(false);

    // The derived (non-extractable) pair key is the vector's pair_key.
    const nonce = new Uint8Array(12);
    const sealed = await seal(keys.pairKey, nonce, hex('00ff'), new Uint8Array());
    const opened = await open(await aesKey(expected.pair_key), nonce, sealed, new Uint8Array());
    expect(opened.ok && toHex(opened.value)).toBe('00ff');
  });
});
