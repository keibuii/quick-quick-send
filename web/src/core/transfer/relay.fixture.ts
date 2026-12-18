// An in-memory room for engine tests: one owner, several receivers, and a
// relay that fans DATA_CHUNK out to subscribers like crates/qqs-relay does.

import type { Bytes } from '../../lib/bytes';
import { generateFileKey, importPairKey, unwrapFileKey } from '../crypto';
import {
  decodeFrame,
  decodeMessage,
  parseFileId,
  type FileId,
  type FrameLimits,
  type Message,
} from '../protocol';
import type { ChunkStore, FramePort } from './ports';
import { ReceiverEngine, type IncomingFile } from './receiver';
import { SenderEngine, type OutgoingFile } from './sender';
import type { ChunkSource } from './chunker';

export const OWNER = 1;
const LIMITS: FrameLimits = { chunkSize: 1 << 20, controlFrameMax: 1 << 16 };
const TEST_TUNING = { ackDelayMs: 5, quietAfterDoneMs: 10, stallMs: 60 };

/** Decides what reaches one receiver: return `null` to drop, or a (changed) message. */
export type Tamper = (peerId: number, message: Message) => Message | null;

export function memoryStore(size: number): ChunkStore & { bytes: Bytes } {
  const bytes = new Uint8Array(size);
  return {
    bytes,
    write(offset, data) {
      bytes.set(data, offset);
      return Promise.resolve();
    },
    read(offset, length) {
      return Promise.resolve(bytes.slice(offset, offset + length));
    },
  };
}

export function bytesSource(data: Bytes, chunkSize: number): ChunkSource {
  return {
    read: (index) => Promise.resolve(data.slice(index * chunkSize, (index + 1) * chunkSize)),
  };
}

function decode(frame: Bytes): { peerId: number; message: Message } {
  const decoded = decodeFrame(frame, LIMITS);
  const message = decoded.ok ? decodeMessage(decoded.value) : decoded;
  if (!decoded.ok || !message.ok) {
    throw new Error('test relay got an invalid frame');
  }
  return { peerId: decoded.value.peerId, message: message.value };
}

type Store = ReturnType<typeof memoryStore>;

export interface RoomOptions {
  file: IncomingFile & OutgoingFile;
  data: Bytes;
  tamper?: Tamper;
  onLiveChunk?: (index: number, room: Room) => void;
  storeFor?: (peerId: number) => Store;
}

/** One owner (peer 1) and its targets, joined by a relay that fans chunks out. */
export class Room {
  readonly receivers = new Map<number, { engine: ReceiverEngine; store: Store }>();
  /** DATA_CHUNK frames the owner sent, by destination (0 = broadcast). */
  readonly sent: { peerId: number; index: number }[] = [];
  readonly sender: SenderEngine;
  private readonly subscribers = new Set<number>();

  constructor(
    private readonly options: RoomOptions,
    fileKey: CryptoKey,
    private readonly pairKeys: Map<number, CryptoKey>,
  ) {
    const { file, data } = options;
    this.sender = new SenderEngine({
      file,
      source: bytesSource(data, file.chunkSize),
      port: this.ownerPort(),
      fileKey,
      ownerPeerId: OWNER,
      pairKeyOf: (peerId) => pairKeys.get(peerId),
    });
    for (const peerId of file.targets) {
      const store = options.storeFor?.(peerId) ?? memoryStore(file.size);
      const port = { sendControl: (frame: Bytes) => toOwner(this.sender, peerId, frame) };
      const engine = new ReceiverEngine({ file, store, port, tuning: TEST_TUNING });
      this.receivers.set(peerId, { engine, store });
    }
  }

  private ownerPort(): FramePort {
    return {
      sendData: async (frame) => {
        const { peerId, message } = decode(frame);
        if (message.type === 'DATA_CHUNK') {
          this.sent.push({ peerId, index: message.body.chunk_index });
          if (peerId === 0) {
            this.options.onLiveChunk?.(message.body.chunk_index, this);
          }
        }
        await this.fanOut(peerId, message);
      },
      sendControl: async (frame) => {
        const { peerId, message } = decode(frame);
        await this.fanOut(peerId, message);
      },
    };
  }

  /** A target subscribes when the owner's KEY_WRAP passes the relay. */
  private async fanOut(peerId: number, message: Message): Promise<void> {
    if (message.type === 'KEY_WRAP') {
      this.subscribers.add(peerId);
    }
    for (const target of peerId === 0 ? [...this.subscribers] : [peerId]) {
      const tampered = this.options.tamper ? this.options.tamper(target, message) : message;
      if (tampered !== null) {
        await this.deliver(target, tampered);
      }
    }
  }

  private async deliver(peerId: number, message: Message): Promise<void> {
    const receiver = this.receivers.get(peerId)?.engine;
    if (receiver === undefined) {
      return;
    }
    if (message.type === 'DATA_CHUNK') {
      await receiver.onChunk(message.body);
    } else if (message.type === 'FILE_DONE') {
      await receiver.onFileDone(message.body);
    } else if (message.type === 'KEY_WRAP') {
      const pairKey = this.pairKeys.get(peerId);
      const direction = { owner: OWNER, target: peerId };
      const key = pairKey && (await unwrapFileKey(message.body, pairKey, direction));
      if (key?.ok === true) {
        await receiver.setFileKey(key.value);
      }
    }
  }
}

export async function createRoom(options: RoomOptions): Promise<Room> {
  const pairKeys = new Map<number, CryptoKey>();
  for (const peerId of options.file.targets) {
    pairKeys.set(peerId, await importPairKey(crypto.getRandomValues(new Uint8Array(32))));
  }
  return new Room(options, await generateFileKey(), pairKeys);
}

/** Feedback always routes to the file owner. */
function toOwner(sender: SenderEngine, from: number, frame: Bytes): Promise<void> {
  const { message } = decode(frame);
  if (message.type === 'CHUNK_ACK') {
    sender.chunkAck(from, message.body.ranges);
  } else if (message.type === 'RESUME_REQUEST') {
    sender.resumeRequest(from, message.body.missing);
  } else if (message.type === 'FILE_VERIFIED') {
    sender.verified(from, message.body.ok);
  } else {
    throw new Error(`unexpected ${message.type} from a receiver`);
  }
  return Promise.resolve();
}

export function testFileId(hex: string): FileId {
  const id = parseFileId(hex);
  if (id === null) {
    throw new Error('bad test file id');
  }
  return id;
}
