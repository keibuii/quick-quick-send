// 12-byte frame header:
// version(1) | msg_type(1) | flags(1) | reserved(1) | length(u32 BE) | peer_id(u32 BE)

import type { Bytes } from '../../lib/bytes';
import { err, ok, type Result } from '../../lib/result';
import { decodeError, type DecodeError } from './errors';
import { requiresEncryptedFlag } from './msg-type';

export const HEADER_LEN = 12;
export const PROTOCOL_VERSION = 1;
/** Spec default for `control_frame_max`; the real value comes from the relay. */
export const DEFAULT_CONTROL_FRAME_MAX = 64 * 1024;
/** DATA_CHUNK payload beyond `chunk_size`: file_id + chunk_index + tag (36), rounded up. */
export const DATA_CHUNK_OVERHEAD_MAX = 64;
export const FLAG_ENCRYPTED = 0b0000_0001;

const DATA_CHUNK_CODE = 0x25;

/** Size limits checked before a payload is read (from `limits` in ROOM_JOINED). */
export interface FrameLimits {
  chunkSize: number;
  controlFrameMax: number;
}

export interface FrameHeader {
  /** Raw code: unknown codes decode, so the session can answer ERROR. */
  msgType: number;
  flags: number;
  length: number;
  peerId: number;
}

export function maxPayload(limits: FrameLimits, msgType: number): number {
  return msgType === DATA_CHUNK_CODE
    ? limits.chunkSize + DATA_CHUNK_OVERHEAD_MAX
    : limits.controlFrameMax;
}

/** Flags a message of this type must carry. */
export function flagsFor(msgType: number): number {
  return requiresEncryptedFlag(msgType) === true ? FLAG_ENCRYPTED : 0;
}

/**
 * Parses and validates the first 12 bytes: version, reserved byte, flag bits,
 * the ENCRYPTED flag against the type, and `length` against `limits`.
 */
export function decodeHeader(bytes: Bytes, limits: FrameLimits): Result<FrameHeader, DecodeError> {
  if (bytes.length < HEADER_LEN) {
    return err(decodeError('truncated_header', 'frame shorter than the 12-byte header'));
  }
  const view = new DataView(bytes.buffer, bytes.byteOffset, HEADER_LEN);
  const version = view.getUint8(0);
  if (version !== PROTOCOL_VERSION) {
    return err(
      decodeError('unsupported_version', `unsupported protocol version ${String(version)}`),
    );
  }
  if (view.getUint8(3) !== 0) {
    return err(decodeError('reserved_nonzero', 'reserved header byte must be 0'));
  }
  const header: FrameHeader = {
    msgType: view.getUint8(1),
    flags: view.getUint8(2),
    length: view.getUint32(4),
    peerId: view.getUint32(8),
  };
  return checkHeader(header, limits);
}

function checkHeader(header: FrameHeader, limits: FrameLimits): Result<FrameHeader, DecodeError> {
  if ((header.flags & ~FLAG_ENCRYPTED) !== 0) {
    return err(decodeError('unknown_flags', `unknown flag bits ${String(header.flags)}`));
  }
  const required = requiresEncryptedFlag(header.msgType);
  if (required !== null && required !== ((header.flags & FLAG_ENCRYPTED) !== 0)) {
    return err(decodeError('flag_mismatch', 'ENCRYPTED flag does not match the message type'));
  }
  const limit = maxPayload(limits, header.msgType);
  if (header.length > limit) {
    return err(
      decodeError('length_exceeds_limit', `payload ${String(header.length)} > ${String(limit)}`),
    );
  }
  return ok(header);
}

/** Writes the 12 header bytes at the start of `out`. */
export function encodeHeader(header: FrameHeader, out: Bytes): void {
  const view = new DataView(out.buffer, out.byteOffset, HEADER_LEN);
  view.setUint8(0, PROTOCOL_VERSION);
  view.setUint8(1, header.msgType);
  view.setUint8(2, header.flags);
  view.setUint8(3, 0);
  view.setUint32(4, header.length);
  view.setUint32(8, header.peerId);
}
