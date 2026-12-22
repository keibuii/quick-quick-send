import { describe, expect, it } from 'vitest';

import type { Args, CommandName, SavedRoom, SessionClient } from '../../core/client';
import type { RoomEvent } from '../../core/session';
import { err, ok } from '../../lib/result';
import { file, LIMITS, peerJoined, id } from './room.fixture';
import { RoomStore } from './store';

const CODE = { enabled: true, pin: '913507', secret: 'c2VjcmV0' };
const CREATED = ok({ roomCode: '4821', code: CODE, limits: LIMITS });

const saved = (roomCode: string, createdAt = 1): SavedRoom => ({
  roomCode,
  role: 'host',
  createdAt,
  limits: LIMITS,
});

/** A worker that answers with `replies` and records what it was asked. */
function fakeWorker(replies: Partial<Record<CommandName, unknown>> = {}) {
  const calls: [CommandName, unknown][] = [];
  let listener: (event: RoomEvent) => void = () => undefined;
  let duringCall: RoomEvent[] = [];
  const client = {
    call: (name: CommandName, args: Args<CommandName>) => {
      calls.push([name, args]);
      duringCall.splice(0).forEach((event) => {
        listener(event);
      });
      return Promise.resolve(replies[name] ?? ok(null));
    },
    subscribe: (onEvent: typeof listener) => {
      listener = onEvent;
      return () => undefined;
    },
  } as unknown as SessionClient;
  const store = new RoomStore(client, { relay: 'https://relay', deviceName: () => 'Mac' });
  return {
    store,
    calls,
    emit: (event: RoomEvent) => {
      listener(event);
    },
    emitDuringNextCall: (...events: RoomEvent[]) => {
      duringCall = events;
    },
  };
}

describe('RoomStore', () => {
  it('shows files as stopped at once, even while the worker cannot tell anyone', async () => {
    const { store, emit, calls } = fakeWorker({
      create_room: CREATED,
      cancel_file: new Promise(() => undefined),
    });
    await store.create();
    emit({ type: 'file_announced', file: file('a'), targets: [2] });
    emit({ type: 'file_announced', file: file('b'), targets: [2] });
    void store.dropFiles([id('a'), id('b')]);
    expect([...(store.get()?.outgoing.values() ?? [])].map((f) => f.stopped)).toEqual([true, true]);
    expect(calls.filter(([name]) => name === 'cancel_file')).toHaveLength(2);
  });

  it('counts picked files that match none, not files left to pick', async () => {
    const wrong = new File(['x'], 'x');
    const right = new File(['a'], 'a');
    const { store, emit } = fakeWorker({ create_room: CREATED, reattach_file: ok(true) });
    await store.create();
    emit({ type: 'file_needs_source', file: file('a') });
    emit({ type: 'file_needs_source', file: file('b') });
    expect(await store.reattach([id('a'), id('b')], [right])).toBe(0);
    expect([...(store.get()?.outgoing.values() ?? [])].map((f) => f.needsSource)).toEqual([
      false,
      true,
    ]);
    const refusing = fakeWorker({ create_room: CREATED, reattach_file: ok(false) });
    await refusing.store.create();
    expect(await refusing.store.reattach([id('b')], [wrong])).toBe(1);
  });

  it('keeps events that arrive before the room is open', async () => {
    const worker = fakeWorker({ resume_room: ok({ role: 'host', code: CODE }) });
    worker.emitDuringNextCall(peerJoined(2, 'Lan'), { type: 'peer_approved', peerId: 2 });
    expect(await worker.store.resume(saved('4821'))).toBeNull();
    expect(worker.store.get()?.peers).toMatchObject([{ name: 'Lan', status: 'approved' }]);
  });

  it('reports why a room could not be opened', async () => {
    const failure = { code: 'ROOM_IN_USE', message: '' };
    const { store } = fakeWorker({ create_room: err(failure) });
    expect(await store.create()).toEqual(failure);
    expect(store.get()).toBeNull();
  });

  it('gives up the seat after a wrong PIN, but still shows why', async () => {
    const { store, calls, emit } = fakeWorker();
    await store.join({ roomCode: '4821', credential: { kind: 'pin', pin: '000000' } });
    emit({ type: 'pairing_failed', reason: 'confirm_failed' });
    expect(store.get()?.end).toEqual({ kind: 'wrong_code' });
    expect(calls.at(-1)?.[0]).toBe('leave_room');
  });

  it('leaves the saved room before it opens another', async () => {
    const { store, calls } = fakeWorker({ create_room: CREATED });
    const forgotten = store.forget('1111');
    await store.create();
    await forgotten;
    expect(calls.map(([name]) => name)).toEqual(['resume_room', 'leave_room', 'create_room']);
  });

  it('takes the chosen offers and turns the others down', async () => {
    const { store, calls, emit } = fakeWorker();
    await store.join({ roomCode: '4821', credential: { kind: 'link', secret: 'x' } });
    emit({ type: 'file_offered', from: 1, file: file('a') });
    emit({ type: 'file_offered', from: 1, file: file('b') });
    await store.answerOffers([id('a'), id('b')], new Set([id('b')]));
    expect(calls.slice(-2)).toEqual([
      ['reject_file', { fileId: id('a') }],
      ['accept_file', { fileId: id('b') }],
    ]);
    expect([...(store.get()?.incoming.values() ?? [])].map((f) => f.state)).toEqual(['receiving']);
  });

  it('goes back to the newest saved room', async () => {
    const rooms = [saved('1111', 1), saved('2222', 2)];
    const { store } = fakeWorker({ saved_rooms: ok(rooms), check_saved_room: ok('held') });
    expect(await store.savedRoom()).toEqual({ saved: rooms[1], ended: null });
  });

  it('still offers the saved room when the relay cannot be asked', async () => {
    const offline = err({ code: 'NETWORK', message: '' });
    const { store } = fakeWorker({ saved_rooms: ok([saved('1111')]), check_saved_room: offline });
    expect(await store.savedRoom()).toEqual({ saved: saved('1111'), ended: null });
  });

  it('tells what is left of a room that has closed', async () => {
    const received = ['1111', '1111', '2222'].map((roomCode) => ({ roomCode, saved: false }));
    const { store } = fakeWorker({
      saved_rooms: ok([saved('1111')]),
      check_saved_room: ok('closed'),
      received_files: ok(received),
    });
    const ended = { ...saved('1111'), seat: 'closed', files: 2 };
    expect(await store.savedRoom()).toEqual({ saved: null, ended });
  });

  it('opens a new room once the old one is left', async () => {
    const { store, calls } = fakeWorker({ create_room: CREATED });
    await store.create();
    expect(await store.createAnother()).toBeNull();
    expect(calls.map(([name]) => name)).toEqual(['create_room', 'leave_room', 'create_room']);
    expect(store.get()?.end).toBeNull();
  });
});
