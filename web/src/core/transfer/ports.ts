// What the engines need from the outside. `core/transport` and `core/storage`
// implement these; tests use in-memory fakes.

import type { Bytes } from '../../lib/bytes';
import { encodeFrame, encodeMessage, type Message } from '../protocol';

export interface FramePort {
  /** DATA_CHUNK frames; resolves once the transport has room (backpressure). */
  sendData(frame: Bytes): Promise<void>;
  sendControl(frame: Bytes): Promise<void>;
}

/** Where a receiver keeps decrypted chunks (OPFS in the app). */
export interface ChunkStore {
  write(offset: number, data: Bytes): Promise<void>;
  read(offset: number, length: number): Promise<Bytes>;
}

export function frameFor(peerId: number, message: Message): Bytes {
  return encodeFrame(encodeMessage(peerId, message));
}
