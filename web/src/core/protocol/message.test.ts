import { describe, expect, it } from 'vitest';

import { DEFAULT_CONTROL_FRAME_MAX, type FrameLimits } from './header';
import { decodeFrame, encodeFrame, FrameDecoder, frameOf } from './frame';
import { decodeMessage, encodeMessage, type Message } from './message';

const LIMITS: FrameLimits = { chunkSize: 1024, controlFrameMax: DEFAULT_CONTROL_FRAME_MAX };
const PING = 0x0e;
const ERROR = 0x3f;
const DATA_CHUNK = 0x25;

function decodeJson(msgType: number, json: string) {
  return decodeMessage(frameOf(msgType, 0, new TextEncoder().encode(json)));
}

describe('control messages', () => {
  it('omit absent optional fields when encoded', () => {
    const join: Message = {
      type: 'JOIN_ROOM',
      body: { room_code: '4821', role: 'member', device_name: 'iPhone', invite_id: 'k3Zp9q' },
    };
    const json = new TextDecoder().decode(encodeMessage(0, join).payload);
    expect(json).toBe(
      '{"room_code":"4821","role":"member","device_name":"iPhone","invite_id":"k3Zp9q"}',
    );
  });

  it('read an error code from a newer peer as UNKNOWN', () => {
    const result = decodeJson(ERROR, '{"code":"NEW_CODE","message":"x"}');
    expect(result.ok && result.value.type === 'ERROR' && result.value.body.code).toBe('UNKNOWN');
  });

  it('reject values outside the wire integer ranges', () => {
    expect(decodeJson(PING, '{"ts":-1}').ok).toBe(false);
    expect(decodeJson(PING, '{"ts":1.5}').ok).toBe(false);
    expect(decodeJson(PING, '{"ts":1700000000000}').ok).toBe(true);
  });
});

describe('FrameDecoder', () => {
  const ping = encodeFrame(encodeMessage(0, { type: 'PING', body: { ts: 1 } }));

  it('splits several frames that arrive in one read', () => {
    const both = new Uint8Array([...ping, ...ping]);
    const result = new FrameDecoder(LIMITS).push(both);
    expect(result.ok && result.value.length).toBe(2);
  });

  it('refuses an oversized frame as soon as its header arrives', () => {
    const header = encodeFrame(frameOf(DATA_CHUNK, 0, new Uint8Array(2048))).subarray(0, 12);
    const result = new FrameDecoder(LIMITS).push(header);
    expect(result.ok ? null : result.error.code).toBe('length_exceeds_limit');
  });

  it('agrees with the one-shot decoder', () => {
    const streamed = new FrameDecoder(LIMITS).push(ping.slice());
    const oneShot = decodeFrame(ping, LIMITS);
    expect(streamed.ok && oneShot.ok && streamed.value[0]).toEqual(oneShot.ok && oneShot.value);
  });
});
