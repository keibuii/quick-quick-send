import { readFile } from 'node:fs/promises';

import { IDBFactory } from 'fake-indexeddb';
import { beforeAll, describe, expect, it } from 'vitest';

import { utf8, type Bytes } from '../../lib/bytes';
import { ok } from '../../lib/result';
import { loadPake, PAKE_MODE, parseSecret } from '../crypto';
import type { FileId } from '../protocol';
import { openDatabase } from '../storage/idb';
import { MemoryDirectory } from '../storage/opfs.fixture';
import { openReceived, releaseReceived } from '../storage/received';
import { loadSession } from '../storage/sessions';
import { listTransfers, markSaved } from '../storage/transfers';
import type { RoomEvent } from './events';
import { HostCode } from './host-code';
import { HostSession } from './host-session';
import { MemberSession } from './member-session';
import { MemoryRelay } from './memory-relay.fixture';

beforeAll(async () => {
  const wasm = new URL('../crypto/wasm/qqs_crypto_wasm_bg.wasm', import.meta.url);
  await loadPake(await readFile(wasm));
});

const ROOM = '4821';
const PIN = '482193';
const TUNING = { ackDelayMs: 5, quietAfterDoneMs: 10, stallMs: 60 };

type EventOf<T extends RoomEvent['type']> = Extract<RoomEvent, { type: T }>;

/** One browser: its storage outlives a session, as across a page reload. */
class Device<S extends HostSession | MemberSession> {
  readonly events: RoomEvent[] = [];
  freeBytes: number | null = null;
  session!: S;
  private stopper = new AbortController();
  private ended: Promise<void> = Promise.resolve();

  private constructor(
    readonly relay: MemoryRelay,
    readonly db: IDBDatabase,
    readonly root: MemoryDirectory,
    private readonly make: (deps: ConstructorParameters<typeof HostSession>[0]) => S,
  ) {}

  static async start<S extends HostSession | MemberSession>(
    relay: MemoryRelay,
    make: (deps: ConstructorParameters<typeof HostSession>[0]) => S,
  ) {
    const db = await openDatabase(new IDBFactory());
    const device = new Device(relay, db, new MemoryDirectory(), make);
    await device.open();
    return device;
  }

  async open(): Promise<void> {
    const saved = await loadSession(this.db, ROOM);
    this.stopper = new AbortController();
    this.session = this.make({
      connect: () => Promise.resolve(ok(this.relay.connect())),
      db: this.db,
      root: this.root,
      emit: (event) => this.events.push(event),
      freeBytes: () => Promise.resolve(this.freeBytes),
      tuning: TUNING,
      reconnect: { random: () => 0 },
      ...(saved === undefined ? {} : { saved }),
    });
    this.ended = this.session.run(this.stopper.signal);
  }

  /** The page goes away; what was saved stays. */
  async shut(): Promise<void> {
    this.stopper.abort();
    await this.ended;
    this.events.length = 0;
  }

  all<T extends RoomEvent['type']>(type: T): EventOf<T>[] {
    return this.events.filter((e): e is EventOf<T> => e.type === type);
  }

  async next<T extends RoomEvent['type']>(type: T, count = 1): Promise<EventOf<T>> {
    for (let i = 0; i < 600 && this.all(type).length < count; i += 1) {
      await new Promise((resolve) => setTimeout(resolve, 5));
    }
    const event = this.all(type)[count - 1];
    if (event === undefined) {
      throw new Error(`no ${type} #${String(count)} in ${this.events.map((e) => e.type).join()}`);
    }
    return event;
  }
}

function startHost(relay: MemoryRelay) {
  const code = Object.assign(new HostCode(true), { pin: PIN });
  const options = { roomCode: ROOM, hostToken: 'host', deviceName: 'Host', code };
  return Device.start(relay, (deps) => new HostSession(deps, options));
}

async function addMember(relay: MemoryRelay, host: Device<HostSession>, peerId: number) {
  const pairing = { mode: PAKE_MODE.pin, password: utf8(PIN), inviteId: null };
  const options = { roomCode: ROOM, deviceName: 'Lan', ...pairing };
  const member = await Device.start(relay, (deps) => new MemberSession(deps, options));
  await host.next('peer_paired', peerId - 1);
  await host.session.approve(peerId, true);
  await member.next('approved');
  return member;
}

async function room(members = 1) {
  const relay = new MemoryRelay();
  const host = await startHost(relay);
  await host.next('joined');
  const joined: Device<MemberSession>[] = [];
  for (let peerId = 2; peerId < members + 2; peerId += 1) {
    joined.push(await addMember(relay, host, peerId));
  }
  const [member] = joined;
  if (member === undefined) throw new Error('no member');
  return { relay, host, members: joined, member };
}

function fileOf(name: string, size: number): { file: File; data: Bytes } {
  const data = crypto.getRandomValues(new Uint8Array(size));
  const options = { type: 'image/png', lastModified: 1_700_000_000_000 };
  return { file: new File([data], name, options), data };
}

async function received(device: Device<HostSession | MemberSession>, fileId: FileId) {
  const file = await openReceived(device.db, device.root, ROOM, fileId);
  return file === null ? null : new Uint8Array(await file.arrayBuffer());
}

describe('file flow', () => {
  it('sends several files to every member that accepts', async () => {
    const { relay, host, members } = await room(2);
    const sent = [fileOf('a.png', 5000), fileOf('ảnh/../b.png', 1024), fileOf('empty.txt', 0)];
    await host.session.sendFiles(sent.map(({ file }) => file));
    for (const member of members) {
      await member.next('file_offered', 3);
      for (const { file } of member.all('file_offered')) {
        expect(await member.session.acceptFile(file.fileId)).toBe(true);
      }
    }
    for (const member of members) {
      await member.next('file_received', 3);
      const offers = member.all('file_offered');
      expect(offers.map((o) => o.file.name)).toEqual(['a.png', 'ảnh_.._b.png', 'empty.txt']);
      for (const [i, offer] of offers.entries()) {
        expect(await received(member, offer.file.fileId)).toEqual(sent[i]?.data);
      }
    }
    // Everybody answered in time: each chunk went up once for both (5 + 1 + 0).
    expect(relay.chunks).toBe(6);
    await host.next('send_progress');
    expect(await listTransfers(host.db, ROOM)).toEqual([]);
  });

  it('sends from a member back to the host', async () => {
    const { host, member } = await room();
    const { file, data } = fileOf('back.png', 3000);
    await member.session.sendFiles([file]);
    const offer = await host.next('file_offered');
    expect(offer.from).toBe(2);
    await host.session.acceptFile(offer.file.fileId);
    await host.next('file_received');
    expect(await received(host, offer.file.fileId)).toEqual(data);
    await releaseReceived(host.db, host.root, ROOM, offer.file.fileId);
    expect(await listTransfers(host.db, ROOM)).toEqual([]);
  });

  it('serves a member that accepts after everyone else is done', async () => {
    const { relay, host, members } = await room(2);
    const { file, data } = fileOf('late.png', 4000);
    await host.session.sendFiles([file]);
    const [first, late] = members;
    if (first === undefined || late === undefined) throw new Error('two members');
    const offer = await first.next('file_offered');
    await first.session.acceptFile(offer.file.fileId);
    // The second member has not answered: nothing is sent until the host insists.
    await host.next('send_waiting');
    expect(relay.chunks).toBe(0);
    host.session.startNow(offer.file.fileId);
    await first.next('file_received');
    await late.next('file_offered');
    await late.session.acceptFile(offer.file.fileId);
    await late.next('file_received');
    expect(await received(late, offer.file.fileId)).toEqual(data);
  });

  it('tells the owner about a rejection and the target about a cancel', async () => {
    const { relay, host, member } = await room();
    await host.session.sendFiles([fileOf('a', 10).file, fileOf('b', 10).file]);
    await member.next('file_offered', 2);
    const [a, b] = member.all('file_offered').map((o) => o.file.fileId);
    if (a === undefined || b === undefined) throw new Error('two offers');
    await member.session.rejectFile(a);
    await host.next('send_progress');
    expect(host.all('send_progress')[0]?.targets.get(2)?.state).toBe('rejected');
    await host.session.cancelFile(b);
    expect(await member.next('file_cancelled')).toMatchObject({ fileId: b, by: 1 });
    expect(relay.chunks).toBe(0);
    expect(await listTransfers(member.db, ROOM)).toEqual([]);
  });

  it('reports refused files and files that do not fit', async () => {
    const { relay, host, member } = await room();
    relay.refuseFiles = 'FILE_TOO_LARGE';
    await host.session.sendFiles([fileOf('big', 10).file]);
    expect(host.all('file_refused')).toMatchObject([{ name: 'big', code: 'FILE_TOO_LARGE' }]);
    relay.refuseFiles = null;
    member.freeBytes = 5;
    await host.session.sendFiles([fileOf('c', 10).file]);
    const offer = await member.next('file_offered');
    expect(await member.session.acceptFile(offer.file.fileId)).toBe(false);
    expect(member.all('file_failed')[0]?.reason).toBe('insufficient_storage');
  });
});

describe('what others send is checked', () => {
  const settle = () => new Promise((resolve) => setTimeout(resolve, 100));

  it('ignores offers that do not fit the room limits', async () => {
    const relay = new MemoryRelay();
    const host = await startHost(relay);
    await host.next('joined');
    // The host offers 1 KiB chunks; the member's room says 2 KiB.
    relay.chunkSize = 2048;
    const member = await addMember(relay, host, 2);
    await host.session.sendFiles([fileOf('a.png', 5000).file]);
    await settle();
    expect(member.all('file_offered')).toEqual([]);
  });

  it('ignores a KEY_WRAP that does not open, then takes the real one', async () => {
    const { relay, host, member } = await room();
    const { file, data } = fileOf('a.png', 3000);
    await host.session.sendFiles([file]);
    const offer = await member.next('file_offered');
    const fileId = offer.file.fileId;
    const forged = new Uint8Array(60);
    const body = { file_id: fileId, wrap_alg: 1, sealed: forged };
    relay.onKeyWrap = (to) => {
      relay.deliver(to, 1, { type: 'KEY_WRAP', body });
    };
    await member.session.acceptFile(fileId);
    await member.next('file_received');
    expect(member.all('file_failed')).toEqual([]);
    expect(await received(member, fileId)).toEqual(data);
  });

  it('forgets the file key once the file is verified', async () => {
    const { host, member } = await room();
    await host.session.sendFiles([fileOf('a.png', 3000).file]);
    const offer = await member.next('file_offered');
    await member.session.acceptFile(offer.file.fileId);
    await member.next('file_received');
    const [record] = await listTransfers(member.db, ROOM);
    expect(record).toMatchObject({ state: 'verified', file_key: null });
  });

  it('takes approvals and kicks only from the host', async () => {
    const { relay, member } = await room();
    relay.deliver(2, 3, { type: 'KICK', body: { peer_id: 2 } });
    relay.deliver(2, 3, { type: 'PEER_APPROVE', body: { approved: false } });
    await settle();
    expect(member.all('kicked')).toEqual([]);
    expect(member.all('rejected')).toEqual([]);
  });

  it('revokes an invite whose user the host refused', async () => {
    const relay = new MemoryRelay();
    const host = await startHost(relay);
    await host.next('joined');
    const { inviteId, secret } = await host.session.addInvite('Lan', false);
    const password = parseSecret(secret);
    if (password === null) throw new Error('bad secret');
    const options = {
      roomCode: ROOM,
      deviceName: 'Lan',
      mode: PAKE_MODE.invite,
      password,
      inviteId,
    };
    const member = await Device.start(relay, (deps) => new MemberSession(deps, options));
    await host.next('peer_paired');
    await host.session.approve(2, false);
    await member.next('rejected');
    expect(relay.inviteUpdates).toEqual([{ add: [inviteId] }, { remove: [inviteId] }]);
  });
});

describe('resume', () => {
  async function transferring(at: number, onChunk: (r: Awaited<ReturnType<typeof room>>) => void) {
    const r = await room();
    const sent = fileOf('resume.png', 40 * 1024 + 7);
    r.relay.onChunk = (count) => {
      if (count === at) onChunk(r);
    };
    await r.host.session.sendFiles([sent.file]);
    const { fileId } = (await r.member.next('file_offered')).file;
    await r.member.session.acceptFile(fileId);
    return { ...r, ...sent, fileId };
  }

  it.each([1, 2])('finishes after peer %i loses its connection', async (peerId) => {
    const r = await transferring(10, ({ relay }) => {
      relay.drop(peerId);
    });
    await r.member.next('file_received');
    expect(await received(r.member, r.fileId)).toEqual(r.data);
    // Nothing like a second copy: only what got lost is sent again.
    expect(r.relay.chunks).toBeLessThan(80);
  });

  it('gives up on a file that can no longer be read', async () => {
    const { host, member } = await room();
    const { file } = fileOf('gone.png', 5000);
    file.slice = () => {
      throw new DOMException('changed on disk', 'NotReadableError');
    };
    await host.session.sendFiles([file]);
    const { fileId } = (await member.next('file_offered')).file;
    await member.session.acceptFile(fileId);
    expect(await host.next('file_failed')).toMatchObject({ fileId, reason: 'unreadable' });
    expect(await member.next('file_cancelled')).toMatchObject({ fileId, reason: 'unreadable' });
  });

  it('finishes after the receiver reloads the page', async () => {
    const r = await transferring(10, ({ member }) => {
      void member.shut().then(() => member.open());
    });
    await r.member.next('file_received');
    expect(await received(r.member, r.fileId)).toEqual(r.data);
    expect(r.member.all('paired')).toEqual([]);
    // Told at once that the file is under way, not offered anew.
    const offered = r.member.events.findIndex((e) => e.type === 'file_offered');
    expect(r.member.events[offered + 1]?.type).toBe('receive_progress');
  });

  it('still knows after a reload which files the user has saved', async () => {
    const { host, member } = await room();
    await host.session.sendFiles([fileOf('a', 10).file, fileOf('b', 10).file]);
    await member.next('file_offered', 2);
    const ids = member.all('file_offered').map((o) => o.file.fileId);
    for (const fileId of ids) {
      await member.session.acceptFile(fileId);
    }
    await member.next('file_received', 2);
    expect(member.all('file_received').map((e) => e.saved)).toEqual([false, false]);

    await markSaved(member.db, ROOM, ids.slice(0, 1));
    await member.shut();
    await member.open();
    await member.next('file_received', 2);
    const saved = member.all('file_received').filter((e) => e.saved);
    expect(saved.map((e) => e.fileId)).toEqual(ids.slice(0, 1));
  });

  it('does not bring back files from before it left and joined again', async () => {
    const { host, member } = await room();
    await host.session.sendFiles([fileOf('a', 10).file]);
    const { fileId } = (await member.next('file_offered')).file;
    await member.session.acceptFile(fileId);
    await member.next('file_received');
    await member.session.leave();
    await member.shut();

    await member.open();
    await host.next('peer_paired', 2);
    await host.session.approve(3, true);
    await member.next('approved');
    await host.session.sendFiles([fileOf('b', 10).file]);
    const later = (await member.next('file_offered')).file;
    await member.shut();
    await member.open();
    await member.next('file_offered');
    expect(member.all('file_offered').map((e) => e.file.fileId)).toEqual([later.fileId]);
    expect(await listTransfers(member.db, ROOM)).toHaveLength(2);
  });

  it('finishes after the owner reloads and picks the same file again', async () => {
    const r = await transferring(10, ({ host }) => {
      void host.shut().then(() => host.open());
    });
    await r.host.next('file_needs_source');
    const other = new File([r.data.slice(1)], r.file.name, { lastModified: r.file.lastModified });
    expect(await r.host.session.reattachFile(r.fileId, other)).toBe(false);
    // Same name, size and time, other bytes: the old key must not encrypt them.
    const edited = r.data.slice();
    edited[0] = (edited[0] ?? 0) ^ 0xff;
    const lookalike = new File([edited], r.file.name, { lastModified: r.file.lastModified });
    expect(await r.host.session.reattachFile(r.fileId, lookalike)).toBe(false);
    expect(await r.host.session.reattachFile(r.fileId, r.file)).toBe(true);
    await r.member.next('file_received');
    expect(await received(r.member, r.fileId)).toEqual(r.data);
  });

  // Android browsers may hand over a copy made just now, under another name.
  it('takes the same bytes again whatever their name and time', async () => {
    const r = await transferring(10, ({ host }) => {
      void host.shut().then(() => host.open());
    });
    await r.host.next('file_needs_source');
    const copy = new File([r.data], '1000012345.png', { lastModified: Date.now() });
    expect(await r.host.session.reattachFile(r.fileId, copy)).toBe(true);
    await r.member.next('file_received');
    expect(await received(r.member, r.fileId)).toEqual(r.data);
  });

  it('goes by the name while no chunk was sent that could tell files apart', async () => {
    const { host, member } = await room();
    const { file, data } = fileOf('unsent.png', 3000);
    await host.session.sendFiles([file]);
    const { fileId } = (await member.next('file_offered')).file;
    await host.shut();
    await host.open();
    await host.next('file_needs_source');
    const other = fileOf('other.png', 3000).file;
    expect(await host.session.reattachFile(fileId, other)).toBe(false);
    const copy = new File([data], file.name, { lastModified: Date.now() });
    expect(await host.session.reattachFile(fileId, copy)).toBe(true);
    // Still waiting for an answer, and shown as such.
    expect((await host.next('send_progress')).targets.get(2)?.state).toBe('pending');
  });

  it('stops sending a picked-again file whose later chunks changed', async () => {
    const r = await transferring(10, ({ host }) => {
      void host.shut().then(() => host.open());
    });
    await r.host.next('file_needs_source');
    // The first chunk matches; chunk 5, sent before the reload, does not.
    const edited = r.data.slice();
    const changed = 5 * 1024 + 3;
    edited[changed] = (edited[changed] ?? 0) ^ 0xff;
    const lookalike = new File([edited], r.file.name, { lastModified: r.file.lastModified });
    expect(await r.host.session.reattachFile(r.fileId, lookalike)).toBe(true);
    expect(await r.host.next('file_failed')).toMatchObject({
      fileId: r.fileId,
      reason: 'unreadable',
    });
    expect(await r.member.next('file_cancelled')).toMatchObject({ reason: 'unreadable' });
    expect(r.member.all('file_received')).toEqual([]);
  });

  it('forgets keys and unfinished files when the room closes, keeps received ones', async () => {
    const { relay, host, member } = await room();
    await host.session.sendFiles([fileOf('kept', 10).file, fileOf('open', 10).file]);
    await member.next('file_offered', 2);
    const [kept] = member.all('file_offered').map((o) => o.file.fileId);
    if (kept === undefined) throw new Error('no offer');
    await member.session.acceptFile(kept);
    await member.next('file_received');
    expect(await loadSession(member.db, ROOM)).toBeDefined();
    relay.deliver(2, 0, { type: 'ROOM_CLOSED', body: { reason: 'expired' } });
    await member.next('room_closed');
    await expect.poll(() => loadSession(member.db, ROOM)).toBeUndefined();
    await expect
      .poll(async () => (await listTransfers(member.db, ROOM)).map((t) => t.file_id))
      .toEqual([kept]);
  });
});
