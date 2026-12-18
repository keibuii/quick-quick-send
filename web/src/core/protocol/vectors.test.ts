// Runs protocol/test-vectors/frames.json against the codec, as
// crates/qqs-protocol/tests/vectors.rs does for the Rust codec.

import * as v from 'valibot';
import { describe, expect, it } from 'vitest';

import vectorFile from '../../../../protocol/test-vectors/frames.json';
import type { Bytes } from '../../lib/bytes';
import { fromHex, toHex } from '../../lib/hex';
import { isFatal } from './errors';
import { decodeFrame, encodeFrame, FrameDecoder, frameOf, type Frame } from './frame';
import type { FrameLimits } from './header';
import {
  decodeMessage,
  encodeMessage,
  isControlMessage,
  type BinaryMessage,
  type Message,
} from './message';
import { MSG_TYPES, msgTypeName } from './msg-type';

const vectorSchema = v.object({
  limits: v.object({ chunk_size: v.number(), control_frame_max: v.number() }),
  valid: v.array(
    v.object({
      name: v.string(),
      hex: v.string(),
      decoded: v.object({
        msg_type: v.string(),
        flags: v.number(),
        peer_id: v.number(),
        payload: v.unknown(),
      }),
    }),
  ),
  invalid: v.array(
    v.object({
      name: v.string(),
      hex: v.string(),
      stage: v.picklist(['frame', 'message']),
      error: v.string(),
    }),
  ),
});

const vectors = v.parse(vectorSchema, vectorFile);
const limits: FrameLimits = {
  chunkSize: vectors.limits.chunk_size,
  controlFrameMax: vectors.limits.control_frame_max,
};

function bytes(hex: string): Bytes {
  const out = fromHex(hex);
  if (out === null) {
    throw new Error(`bad hex in vectors: ${hex.slice(0, 16)}…`);
  }
  return out;
}

function unwrap<T>(result: { ok: true; value: T } | { ok: false; error: { reason: string } }): T {
  if (!result.ok) {
    throw new Error(result.error.reason);
  }
  return result.value;
}

/** Binary payloads in the vector file's notation (hex for bytes). */
function binaryValue(message: BinaryMessage): unknown {
  switch (message.type) {
    case 'PAKE_MSG':
      return { raw: toHex(message.body.raw) };
    case 'KEY_CONFIRM':
      return { mac: toHex(message.body.mac) };
    case 'MANIFEST':
    case 'IDENTITY_KEY':
    case 'ROSTER':
      return { sealed: toHex(message.body.sealed) };
    case 'KEY_WRAP': {
      const { file_id, wrap_alg, sealed } = message.body;
      return { file_id, wrap_alg, sealed: toHex(sealed) };
    }
    case 'DATA_CHUNK': {
      const { file_id, chunk_index, sealed } = message.body;
      return { file_id, chunk_index, sealed: toHex(sealed) };
    }
    case 'FILE_DONE':
      return { file_id: message.body.file_id, sealed: toHex(message.body.sealed) };
  }
}

function decodeJson(msgType: number, payload: unknown): Message {
  const json = new TextEncoder().encode(JSON.stringify(payload));
  return unwrap(decodeMessage(frameOf(msgType, 0, json)));
}

/** Feeds `wire` one byte at a time. */
function streamDecode(wire: Uint8Array) {
  const decoder = new FrameDecoder(limits);
  const frames: Frame[] = [];
  for (const byte of wire) {
    const result = decoder.push(Uint8Array.of(byte));
    if (!result.ok) {
      return result;
    }
    frames.push(...result.value);
  }
  return { ok: true as const, value: frames };
}

describe('valid frame vectors', () => {
  it.each(vectors.valid)('$name', ({ hex, decoded }) => {
    const wire = bytes(hex);
    const frame = unwrap(decodeFrame(wire, limits));
    expect(msgTypeName(frame.msgType)).toBe(decoded.msg_type);
    expect(frame.flags).toBe(decoded.flags);
    expect(frame.peerId).toBe(decoded.peer_id);

    const message = unwrap(decodeMessage(frame));
    if (isControlMessage(message)) {
      // JSON compares by value (key order and whitespace are not canonical),
      // after the expected payload goes through the same decoder: unknown
      // fields are dropped on both sides.
      expect(message).toEqual(decodeJson(frame.msgType, decoded.payload));
      const again = encodeFrame(encodeMessage(frame.peerId, message));
      expect(unwrap(decodeMessage(unwrap(decodeFrame(again, limits))))).toEqual(message);
    } else {
      expect(binaryValue(message)).toEqual(decoded.payload);
      expect(encodeFrame(encodeMessage(frame.peerId, message))).toEqual(wire);
    }

    expect(unwrap(streamDecode(wire))).toEqual([frame]);
  });

  it('cover every known message type', () => {
    const covered = new Set(vectors.valid.map((vector) => vector.decoded.msg_type));
    for (const name of Object.keys(MSG_TYPES)) {
      expect(covered, `no vector for ${name}`).toContain(name);
    }
  });
});

describe('invalid frame vectors', () => {
  const byStage = (stage: 'frame' | 'message') =>
    vectors.invalid.filter((vector) => vector.stage === stage);

  it.each(byStage('frame'))('$name is fatal', ({ hex, error }) => {
    const wire = bytes(hex);
    const result = decodeFrame(wire, limits);
    expect(result.ok ? null : result.error.code).toBe(error);
    expect(!result.ok && isFatal(result.error)).toBe(true);

    // A stream cannot tell "truncated" from "not arrived yet", and extra
    // bytes are the start of the next frame.
    const streamed = streamDecode(wire);
    if (error === 'truncated_header' || error === 'truncated_payload') {
      expect(unwrap(streamed)).toEqual([]);
    } else if (error === 'trailing_bytes') {
      expect(unwrap(streamed)).toHaveLength(1);
    } else {
      expect(streamed.ok ? null : streamed.error.code).toBe(error);
    }
  });

  it.each(byStage('message'))('$name keeps the connection', ({ hex, error }) => {
    const result = decodeMessage(unwrap(decodeFrame(bytes(hex), limits)));
    expect(result.ok ? null : result.error.code).toBe(error);
    expect(!result.ok && isFatal(result.error)).toBe(false);
  });
});
