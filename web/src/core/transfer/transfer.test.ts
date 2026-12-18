import { describe, expect, it } from 'vitest';

import { chunkCount } from './chunker';
import { createRoom, memoryStore, OWNER, testFileId, type Room } from './relay.fixture';

const CHUNK = 1024;
const FILE_ID = testFileId('00112233445566778899aabbccddeeff');

function fileOf(size: number, targets: number[]) {
  const totalChunks = chunkCount(size, CHUNK);
  return { fileId: FILE_ID, size, chunkSize: CHUNK, totalChunks, ownerPeerId: OWNER, targets };
}

function randomData(size: number) {
  const data = new Uint8Array(size);
  for (let offset = 0; offset < size; offset += 65536) {
    crypto.getRandomValues(data.subarray(offset, offset + 65536));
  }
  return data;
}

/** Accepts for `peers`, runs the owner until every target settles. */
async function run(room: Room, peers: number[]) {
  const controller = new AbortController();
  const timeout = setTimeout(() => {
    controller.abort();
  }, 5000);
  for (const peerId of peers) {
    await room.sender.accept(peerId);
  }
  await room.sender.run(controller.signal);
  clearTimeout(timeout);
  expect(controller.signal.aborted).toBe(false);
}

function states(room: Room) {
  return [...room.receivers.values()].map(({ engine }) => engine.currentState);
}

describe('transfer', () => {
  it('delivers a file byte for byte to every receiver', async () => {
    const data = randomData(10 * CHUNK + 300);
    const room = await createRoom({ file: fileOf(data.length, [2, 3, 4]), data });
    await run(room, [2, 3, 4]);
    expect(states(room)).toEqual(['verified', 'verified', 'verified']);
    for (const { store } of room.receivers.values()) {
      expect(store.bytes).toEqual(data);
    }
    expect(room.sent.every(({ peerId }) => peerId === 0)).toBe(true);
  });

  it('resends only what a receiver lost, to that receiver', async () => {
    const data = randomData(12 * CHUNK);
    const lost = new Set([3, 4, 5, 9]);
    // Drop each lost chunk once only: resends get through.
    const seen = new Set<number>();
    const room = await createRoom({
      file: fileOf(data.length, [2, 3]),
      data,
      tamper: (peerId, m) => {
        if (peerId !== 3 || m.type !== 'DATA_CHUNK' || !lost.has(m.body.chunk_index)) {
          return m;
        }
        const first = !seen.has(m.body.chunk_index);
        seen.add(m.body.chunk_index);
        return first ? null : m;
      },
    });
    await run(room, [2, 3]);
    expect(states(room)).toEqual(['verified', 'verified']);
    const resent = room.sent.filter(({ peerId }) => peerId !== 0);
    expect(resent.map(({ index }) => index).sort((a, b) => a - b)).toEqual([...lost]);
    expect(resent.every(({ peerId }) => peerId === 3)).toBe(true);
  });

  it('serves a late acceptor the chunks it missed', async () => {
    const data = randomData(8 * CHUNK);
    const room = await createRoom({
      file: fileOf(data.length, [2, 3]),
      data,
      onLiveChunk: (index, r) => {
        if (index === 4) {
          void r.sender.accept(3);
        }
      },
    });
    await run(room, [2]);
    expect(states(room)).toEqual(['verified', 'verified']);
    expect(room.receivers.get(3)?.store.bytes).toEqual(data);
  });

  it('asks again for a chunk that fails authentication', async () => {
    const data = randomData(4 * CHUNK);
    let corrupted = false;
    const room = await createRoom({
      file: fileOf(data.length, [2]),
      data,
      tamper: (_peer, m) => {
        if (m.type !== 'DATA_CHUNK' || m.body.chunk_index !== 1 || corrupted) {
          return m;
        }
        corrupted = true;
        const sealed = m.body.sealed.slice();
        sealed[0] = (sealed[0] ?? 0) ^ 1;
        return { ...m, body: { ...m.body, sealed } };
      },
    });
    await run(room, [2]);
    expect(states(room)).toEqual(['verified']);
    expect(room.sent.filter(({ peerId }) => peerId === 2).map(({ index }) => index)).toEqual([1]);
  });

  it('gets FILE_DONE again when it was lost', async () => {
    const data = randomData(3 * CHUNK);
    let dropped = false;
    const room = await createRoom({
      file: fileOf(data.length, [2]),
      data,
      tamper: (_peer, m) => {
        if (m.type === 'FILE_DONE' && !dropped) {
          dropped = true;
          return null;
        }
        return m;
      },
    });
    await run(room, [2]);
    expect(states(room)).toEqual(['verified']);
  });

  it('sends an empty file', async () => {
    const data = new Uint8Array(0);
    const room = await createRoom({ file: fileOf(0, [2]), data });
    await run(room, [2]);
    expect(states(room)).toEqual(['verified']);
  });

  it('reports a hash mismatch to the owner', async () => {
    const data = randomData(2 * CHUNK);
    const faulty = memoryStore(data.length);
    const write = faulty.write.bind(faulty);
    faulty.write = (offset, bytes) =>
      write(
        offset,
        bytes.map((b) => b ^ 0xff),
      );
    const room = await createRoom({ file: fileOf(data.length, [2]), data, storeFor: () => faulty });
    await run(room, [2]);
    expect(states(room)).toEqual(['failed']);
  });

  it('stops serving targets that reject or leave', async () => {
    const data = randomData(3 * CHUNK);
    const room = await createRoom({ file: fileOf(data.length, [2, 3, 4]), data });
    room.sender.reject(3);
    room.sender.targetGone(4);
    await run(room, [2]);
    expect(room.receivers.get(2)?.engine.currentState).toBe('verified');
  });
});
