// Frames from the relay, decoded. Relay → client `peer_id` is the source.

import type { Bytes } from '../../lib/bytes';
import { err, ok, type Result } from '../../lib/result';
import {
  decodeFrame,
  decodeMessage,
  DEFAULT_CONTROL_FRAME_MAX,
  type DecodeError,
  type FrameLimits,
  type Message,
} from '../protocol';

export interface Inbound {
  from: number;
  message: Message;
}

/** Before ROOM_JOINED the chunk size is unknown: accept up to the largest the relay allows. */
export const PRE_JOIN_LIMITS: FrameLimits = {
  chunkSize: 1024 * 1024,
  controlFrameMax: DEFAULT_CONTROL_FRAME_MAX,
};

export function decodeInbound(bytes: Bytes, limits: FrameLimits): Result<Inbound, DecodeError> {
  const frame = decodeFrame(bytes, limits);
  if (!frame.ok) {
    return frame;
  }
  const message = decodeMessage(frame.value);
  return message.ok ? ok({ from: frame.value.peerId, message: message.value }) : err(message.error);
}
