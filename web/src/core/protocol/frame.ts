// Whole frames: one-shot decoding for message transports (one WebSocket
// message = one frame) and a streaming decoder for byte streams (WebTransport).

import { err, ok, type Result } from '../../lib/result';
import { decodeError, type DecodeError } from './errors';
import {
  decodeHeader,
  encodeHeader,
  flagsFor,
  HEADER_LEN,
  type FrameHeader,
  type FrameLimits,
} from './header';

export interface Frame {
  /** Raw header code; see `msgTypeName`. */
  msgType: number;
  flags: number;
  /** Client → relay: destination (0 = relay / broadcast). Relay → client: source. */
  peerId: number;
  /** A view into the received bytes, not a copy. */
  payload: Uint8Array;
}

/** A frame with the flags its type requires. */
export function frameOf(msgType: number, peerId: number, payload: Uint8Array): Frame {
  return { msgType, flags: flagsFor(msgType), peerId, payload };
}

export function encodeFrame(frame: Frame): Uint8Array {
  const out = new Uint8Array(HEADER_LEN + frame.payload.length);
  encodeHeader({ ...frame, length: frame.payload.length }, out);
  out.set(frame.payload, HEADER_LEN);
  return out;
}

/** Decodes exactly one frame from a complete message. */
export function decodeFrame(bytes: Uint8Array, limits: FrameLimits): Result<Frame, DecodeError> {
  const header = decodeHeader(bytes, limits);
  if (!header.ok) {
    return header;
  }
  const end = HEADER_LEN + header.value.length;
  if (bytes.length < end) {
    return err(decodeError('truncated_payload', 'payload shorter than header length'));
  }
  if (bytes.length > end) {
    return err(decodeError('trailing_bytes', 'bytes after the end of the frame'));
  }
  return ok(frameFrom(header.value, bytes.subarray(HEADER_LEN, end)));
}

function frameFrom(header: FrameHeader, payload: Uint8Array): Frame {
  return { msgType: header.msgType, flags: header.flags, peerId: header.peerId, payload };
}

/**
 * Incremental decoder for a byte stream. The header, length limit included,
 * is checked as soon as its 12 bytes arrive, so an oversized frame is refused
 * before its payload is buffered. After an error the stream must be closed.
 */
export class FrameDecoder {
  private buffer: Uint8Array = new Uint8Array(0);
  private header: FrameHeader | null = null;

  constructor(private readonly limits: FrameLimits) {}

  /**
   * Appends `bytes` and returns every frame that is now complete. Takes
   * ownership of `bytes`: the caller must not write to it afterwards.
   */
  push(bytes: Uint8Array): Result<Frame[], DecodeError> {
    this.buffer = concat(this.buffer, bytes);
    const frames: Frame[] = [];
    for (;;) {
      const next = this.next();
      if (!next.ok) {
        return next;
      }
      if (next.value === null) {
        return ok(frames);
      }
      frames.push(next.value);
    }
  }

  private next(): Result<Frame | null, DecodeError> {
    if (this.header === null) {
      if (this.buffer.length < HEADER_LEN) {
        return ok(null);
      }
      const header = decodeHeader(this.buffer, this.limits);
      if (!header.ok) {
        return header;
      }
      this.header = header.value;
    }
    const end = HEADER_LEN + this.header.length;
    if (this.buffer.length < end) {
      return ok(null);
    }
    const frame = frameFrom(this.header, this.buffer.slice(HEADER_LEN, end));
    this.buffer = this.buffer.subarray(end);
    this.header = null;
    return ok(frame);
  }
}

function concat(a: Uint8Array, b: Uint8Array): Uint8Array {
  if (a.length === 0) {
    return b;
  }
  const out = new Uint8Array(a.length + b.length);
  out.set(a);
  out.set(b, a.length);
  return out;
}
