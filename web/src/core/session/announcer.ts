// FILE_ANNOUNCE ⇄ FILE_ANNOUNCE_ACK: registers a file with the relay and
// waits for its answer, across reconnects.

import { toHex } from '../../lib/hex';
import { err, ok, type Result } from '../../lib/result';
import {
  parseFileId,
  type ControlBody,
  type ErrorCode,
  type FileId,
  type Message,
} from '../protocol';

type Ack = ControlBody<'FILE_ANNOUNCE_ACK'>;

export type Announcement = Omit<ControlBody<'FILE_ANNOUNCE'>, 'file_id'>;

export interface Refused {
  code: ErrorCode;
  message: string;
}

export class Announcer {
  private readonly pending = new Map<FileId, (ack: Ack | null) => void>();
  private closed = false;

  constructor(private readonly send: (message: Message) => Promise<void>) {}

  /** The new file's id, once the relay took it. */
  async announce(announcement: Announcement): Promise<Result<FileId, Refused>> {
    while (!this.closed) {
      // A fresh id on every try: if only the answer was lost, the relay
      // already knows the old one and would refuse it.
      const fileId = randomFileId();
      const answer = new Promise<Ack | null>((resolve) => this.pending.set(fileId, resolve));
      // A failed send means disconnected: `onRejoined` triggers the next try.
      this.send({ type: 'FILE_ANNOUNCE', body: { file_id: fileId, ...announcement } }).catch(
        () => undefined,
      );
      const ack = await answer;
      this.pending.delete(fileId);
      if (ack !== null) {
        return ack.ok
          ? ok(fileId)
          : err({ code: ack.code ?? 'UNKNOWN', message: ack.message ?? '' });
      }
    }
    return err({ code: 'UNKNOWN', message: 'the session ended' });
  }

  /** The session ended: nobody will answer. */
  close(): void {
    this.closed = true;
    this.onRejoined();
  }

  onAck(ack: Ack): void {
    this.pending.get(ack.file_id)?.(ack);
  }

  onRejoined(): void {
    for (const resolve of [...this.pending.values()]) {
      resolve(null);
    }
  }
}

function randomFileId(): FileId {
  const id = parseFileId(toHex(crypto.getRandomValues(new Uint8Array(16))));
  if (id === null) {
    throw new Error('unreachable: 16 bytes always make a file id');
  }
  return id;
}
