// What sending and receiving files need from the room session.

import type { Message } from '../protocol';
import type { FramePort } from '../transfer/ports';
import type { FileEvent } from './file-events';

export interface FilesDeps {
  roomCode: string;
  ownPeerId: number;
  db: IDBDatabase;
  /** Holds frames while disconnected; fails only once the session has ended. */
  port: FramePort;
  /** Fails while disconnected. */
  send(peerId: number, message: Message): Promise<void>;
  /** The key shared with an approved peer. */
  pairKeyOf(peerId: number): CryptoKey | undefined;
  emit(event: FileEvent): void;
}
