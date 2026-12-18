// Which side of file transfer handles which message.

import type { Message } from '../protocol';
import type { IncomingFiles } from './incoming-files';
import type { OutgoingFiles } from './outgoing-files';

const FILE_TYPES = [
  'FILE_ANNOUNCE_ACK',
  'MANIFEST',
  'FILE_ACCEPT',
  'FILE_REJECT',
  'KEY_WRAP',
  'DATA_CHUNK',
  'CHUNK_ACK',
  'RESUME_REQUEST',
  'FILE_DONE',
  'FILE_VERIFIED',
  'CANCEL',
] as const;

export type FileMessage = Message & { type: (typeof FILE_TYPES)[number] };

export function isFileMessage(message: Message): message is FileMessage {
  return (FILE_TYPES as readonly string[]).includes(message.type);
}

export async function routeFileMessage(
  { outgoing, incoming }: { outgoing: OutgoingFiles; incoming: IncomingFiles },
  from: number,
  message: FileMessage,
): Promise<void> {
  switch (message.type) {
    case 'DATA_CHUNK':
      return incoming.onChunk(from, message.body);
    case 'MANIFEST':
      return incoming.onManifest(from, message.body.sealed);
    case 'KEY_WRAP':
      return incoming.onKeyWrap(from, message.body);
    case 'FILE_DONE':
      return incoming.onFileDone(from, message.body);
    case 'FILE_ANNOUNCE_ACK':
      outgoing.onAnnounceAck(message.body);
      return;
    case 'CANCEL': {
      // The relay always fills in `file_id` when it forwards a CANCEL.
      const { file_id: fileId, reason } = message.body;
      if (fileId !== undefined) {
        outgoing.onCancel(from, fileId, reason);
        await incoming.onCancel(from, fileId, reason);
      }
      return;
    }
    case 'FILE_ACCEPT':
    case 'FILE_REJECT':
    case 'CHUNK_ACK':
    case 'RESUME_REQUEST':
    case 'FILE_VERIFIED':
      return outgoing.onFeedback(from, message);
  }
}
