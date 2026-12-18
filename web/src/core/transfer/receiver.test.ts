import { describe, expect, it } from 'vitest';

import { generateFileKey, sealChunk } from '../crypto';
import { decodeFrame, decodeMessage, type Message } from '../protocol';
import { memoryStore, testFileId } from './relay.fixture';
import { ReceiverEngine } from './receiver';

const FILE_ID = testFileId('ffeeddccbbaa99887766554433221100');
const LIMITS = { chunkSize: 1 << 20, controlFrameMax: 1 << 16 };

function sentMessages() {
  const messages: Message[] = [];
  const port = {
    sendControl(frame: Uint8Array<ArrayBuffer>) {
      const decoded = decodeFrame(frame, LIMITS);
      const message = decoded.ok ? decodeMessage(decoded.value) : null;
      if (message?.ok === true) {
        messages.push(message.value);
      }
      return Promise.resolve();
    },
  };
  return { messages, port };
}

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

describe('ReceiverEngine', () => {
  it('asks for holes behind the newest chunk when chunks stop coming', async () => {
    const file = { fileId: FILE_ID, size: 8 * 16, chunkSize: 16, totalChunks: 8, ownerPeerId: 1 };
    const { messages, port } = sentMessages();
    const receiver = new ReceiverEngine({
      file,
      store: memoryStore(file.size),
      port,
      tuning: { stallMs: 20, ackDelayMs: 1 },
    });
    const fileKey = await generateFileKey();
    await receiver.setFileKey(fileKey);
    for (const index of [0, 3]) {
      const position = { fileId: FILE_ID, chunkIndex: index, totalChunks: 8 };
      await receiver.onChunk(await sealChunk(fileKey, position, new Uint8Array(16)));
    }
    await sleep(35);
    receiver.dispose();

    const resume = messages.find((m) => m.type === 'RESUME_REQUEST');
    // Chunks 4..7 are still ahead of the live front: not requested yet.
    expect(resume?.body).toEqual({ file_id: FILE_ID, missing: [[1, 3]] });
    const ack = messages.find((m) => m.type === 'CHUNK_ACK');
    expect(ack?.body).toEqual({
      file_id: FILE_ID,
      ranges: [
        [0, 1],
        [3, 4],
      ],
    });
  });
});
