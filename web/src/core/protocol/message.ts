// A frame payload decoded according to its header type, and the reverse.

import type { Bytes } from '../../lib/bytes';
import * as v from 'valibot';

import { err, ok, type Result } from '../../lib/result';
import {
  decodeDataChunk,
  decodeFileDone,
  decodeKeyWrap,
  encodeDataChunk,
  encodeFileDone,
  encodeKeyWrap,
  NONCE_LEN,
  TAG_LEN,
  type DataChunk,
  type FileDone,
  type KeyWrap,
} from './binary';
import { CONTROL_SCHEMAS, type ControlMessage, type ControlType } from './control-schema';
import { decodeError, type DecodeError } from './errors';
import { frameOf, type Frame } from './frame';
import { MSG_TYPES, msgTypeName, type MsgTypeName } from './msg-type';

const KEY_CONFIRM_LEN = 32;

/** Binary messages; byte fields are views into the frame. */
export type BinaryMessage =
  | { type: 'PAKE_MSG'; body: { raw: Bytes } }
  | { type: 'KEY_CONFIRM'; body: { mac: Bytes } }
  | { type: 'MANIFEST' | 'IDENTITY_KEY' | 'ROSTER'; body: { sealed: Bytes } }
  | { type: 'KEY_WRAP'; body: KeyWrap }
  | { type: 'DATA_CHUNK'; body: DataChunk }
  | { type: 'FILE_DONE'; body: FileDone };

export type Message = ControlMessage | BinaryMessage;

const utf8 = new TextDecoder('utf-8', { fatal: true });
const utf8Encoder = new TextEncoder();

export function decodeMessage(frame: Frame): Result<Message, DecodeError> {
  const type = msgTypeName(frame.msgType);
  if (type === null) {
    return err(decodeError('unknown_msg_type', `unknown message type ${String(frame.msgType)}`));
  }
  return isControlType(type)
    ? decodeControl(type, frame.payload)
    : decodeBinary(type, frame.payload);
}

function isControlType(type: MsgTypeName): type is ControlType {
  return MSG_TYPES[type].kind === 'json';
}

function decodeControl(type: ControlType, payload: Bytes): Result<Message, DecodeError> {
  let json: unknown;
  try {
    json = JSON.parse(utf8.decode(payload));
  } catch {
    return err(decodeError('invalid_payload', `${type}: not UTF-8 JSON`));
  }
  const parsed = v.safeParse(CONTROL_SCHEMAS[type], json);
  if (!parsed.success) {
    const reason = parsed.issues.map((issue) => issue.message).join('; ');
    return err(decodeError('invalid_payload', `${type}: ${reason}`));
  }
  return ok({ type, body: parsed.output } as ControlMessage);
}

function decodeBinary(
  type: Exclude<MsgTypeName, ControlType>,
  payload: Bytes,
): Result<Message, DecodeError> {
  const tooShort = (min: number, what: string) =>
    err(
      decodeError(
        'invalid_payload',
        `${type}: ${what} (${String(payload.length)} < ${String(min)})`,
      ),
    );
  switch (type) {
    case 'PAKE_MSG':
      return payload.length < 1 ? tooShort(1, 'empty') : ok({ type, body: { raw: payload } });
    case 'KEY_CONFIRM':
      return payload.length === KEY_CONFIRM_LEN
        ? ok({ type, body: { mac: payload } })
        : err(decodeError('invalid_payload', 'KEY_CONFIRM: MAC must be 32 bytes'));
    case 'MANIFEST':
    case 'IDENTITY_KEY':
    case 'ROSTER':
      return payload.length < NONCE_LEN + TAG_LEN
        ? tooShort(NONCE_LEN + TAG_LEN, 'shorter than nonce + tag')
        : ok({ type, body: { sealed: payload } });
    case 'KEY_WRAP':
      return mapBody(type, decodeKeyWrap(payload));
    case 'DATA_CHUNK':
      return mapBody(type, decodeDataChunk(payload));
    case 'FILE_DONE':
      return mapBody(type, decodeFileDone(payload));
  }
}

function mapBody<T extends 'KEY_WRAP' | 'DATA_CHUNK' | 'FILE_DONE'>(
  type: T,
  body: Result<Extract<BinaryMessage, { type: T }>['body'], DecodeError>,
): Result<Message, DecodeError> {
  return body.ok ? ok({ type, body: body.value } as Message) : body;
}

/** The frame carrying `message` to `peerId` (0 = relay / broadcast). */
export function encodeMessage(peerId: number, message: Message): Frame {
  return frameOf(MSG_TYPES[message.type].code, peerId, payloadOf(message));
}

export function isControlMessage(message: Message): message is ControlMessage {
  return MSG_TYPES[message.type].kind === 'json';
}

function payloadOf(message: Message): Bytes {
  // JSON.stringify drops absent optional fields, as the Rust codec does.
  return isControlMessage(message)
    ? utf8Encoder.encode(JSON.stringify(message.body))
    : binaryPayload(message);
}

function binaryPayload(message: BinaryMessage): Bytes {
  switch (message.type) {
    case 'PAKE_MSG':
      return message.body.raw;
    case 'KEY_CONFIRM':
      return message.body.mac;
    case 'MANIFEST':
    case 'IDENTITY_KEY':
    case 'ROSTER':
      return message.body.sealed;
    case 'KEY_WRAP':
      return encodeKeyWrap(message.body);
    case 'DATA_CHUNK':
      return encodeDataChunk(message.body);
    case 'FILE_DONE':
      return encodeFileDone(message.body);
  }
}
