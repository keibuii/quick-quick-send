import { readFile } from 'node:fs/promises';

import { IDBFactory } from 'fake-indexeddb';
import { beforeAll, expect, it } from 'vitest';

import { err, ok } from '../../lib/result';
import { loadPake } from '../crypto';
import type { RoomEvent, SeatState } from '../session';
import { MemoryRelay } from '../session/memory-relay.fixture';
import { TEST_LIMITS } from '../session/session.fixture';
import { openDatabase } from '../storage/idb';
import { MemoryDirectory } from '../storage/opfs.fixture';
import type { Args, CommandName, Commands, Credential, WorkerMessage } from './commands';
import { serve, type ClientPort } from './serve';
import { SessionService } from './service';
import { SessionClient, type WorkerPort } from './session-client';

beforeAll(async () => {
  const wasm = new URL('../crypto/wasm/qqs_crypto_wasm_bg.wasm', import.meta.url);
  await loadPake(await readFile(wasm));
});

const RELAY = 'https://relay.example';
const ROOM = '4821';
const CREATED = {
  room_code: ROOM,
  host_token: 'host',
  expires_at: '2026-12-18T12:00:00Z',
  endpoints: { ws: 'wss://relay.example/v1/ws' },
  wt_mode: 'off',
  send_policy: 'host_and_members',
  limits: TEST_LIMITS,
};

/** Both ends of a worker's message port; copies messages as a real one does. */
function workerPorts(): { main: WorkerPort; worker: ClientPort } {
  const worker: ClientPort = {
    onmessage: null,
    postMessage: (message: WorkerMessage) => {
      const data = structuredClone(message);
      queueMicrotask(() => main.onmessage?.(new MessageEvent('message', { data })));
    },
  };
  const main: WorkerPort = {
    onmessage: null,
    onerror: null,
    postMessage: (message) => {
      const data = structuredClone(message) as never;
      queueMicrotask(() => worker.onmessage?.(new MessageEvent('message', { data })));
    },
  };
  return { main, worker };
}

/** One browser: the UI's client, its worker, and storage shared by its tabs. */
class Browser {
  readonly events: RoomEvent[] = [];
  readonly urls: string[] = [];
  online = true;
  /** Rooms this browser asked the relay for. */
  roomsCreated = 0;
  /** The relay's answer about a saved room. */
  seat: SeatState = 'held';
  private locked = false;
  private readonly database = openDatabase(new IDBFactory());
  private readonly root = new MemoryDirectory();

  constructor(private readonly relay: MemoryRelay) {}

  tab(): Tab {
    const { main, worker } = workerPorts();
    serve(worker, this.service(worker));
    const client = new SessionClient(main);
    client.subscribe((event) => this.events.push(event));
    return new Tab(client);
  }

  async next<T extends RoomEvent['type']>(type: T, from = 0) {
    for (let i = 0; i < 600; i += 1) {
      const event = this.events
        .slice(from)
        .find((e): e is Extract<RoomEvent, { type: T }> => e.type === type);
      if (event !== undefined) return event;
      await new Promise((resolve) => setTimeout(resolve, 5));
    }
    throw new Error(`no ${type} in ${this.events.map((e) => e.type).join()}`);
  }

  private async service(port: ClientPort): Promise<SessionService> {
    return new SessionService({
      db: await this.database,
      root: this.root,
      connect: (url) => {
        this.urls.push(url);
        return Promise.resolve(this.online ? ok(this.relay.connect()) : err('offline'));
      },
      lockRoom: () => {
        if (this.locked) return Promise.resolve(null);
        this.locked = true;
        return Promise.resolve(() => {
          this.locked = false;
        });
      },
      emit: (event) => {
        port.postMessage({ kind: 'event', event });
      },
      fetch: (url) => {
        if (url === `${RELAY}/api/v1/rooms/${ROOM}/seat`) {
          return Promise.resolve(new Response(JSON.stringify({ seat: this.seat })));
        }
        this.roomsCreated += 1;
        return Promise.resolve(new Response(JSON.stringify(CREATED), { status: 201 }));
      },
      session: {
        freeBytes: () => Promise.resolve(null),
        tuning: { ackDelayMs: 5, quietAfterDoneMs: 10, stallMs: 60 },
        reconnect: { random: () => 0 },
      },
    });
  }
}

class Tab {
  constructor(readonly client: SessionClient) {}

  /** The command's result; fails the test on a failure reply. */
  async do<K extends CommandName>(name: K, args: Args<K>): Promise<Commands[K]['result']> {
    const reply = await this.client.call(name, args);
    if (!reply.ok) throw new Error(`${name}: ${reply.error.code}`);
    return reply.value;
  }

  async failure<K extends CommandName>(name: K, args: Args<K>): Promise<string | null> {
    const reply = await this.client.call(name, args);
    return reply.ok ? null : reply.error.code;
  }
}

async function hosting() {
  const relay = new MemoryRelay();
  const browser = new Browser(relay);
  const tab = browser.tab();
  const created = await tab.do('create_room', {
    relay: RELAY,
    deviceName: 'Host',
    sharedCode: true,
  });
  await browser.next('joined');
  return { relay, host: browser, hostTab: tab, created };
}

async function join(relay: MemoryRelay, credential: Credential) {
  const member = new Browser(relay);
  const memberTab = member.tab();
  await memberTab.do('join_room', { relay: RELAY, roomCode: ROOM, deviceName: 'Lan', credential });
  return { member, memberTab };
}

it('sends a file between two browsers, from room creation to saving it', async () => {
  const { relay, host, hostTab, created } = await hosting();
  expect(created.roomCode).toBe(ROOM);
  expect(host.urls).toEqual(['wss://relay.example/v1/ws']);
  const { member, memberTab } = await join(relay, { kind: 'pin', pin: created.code.pin });
  const paired = await host.next('peer_paired');
  await hostTab.do('approve', { peerId: paired.peerId, approved: true });
  await member.next('approved');

  const data = crypto.getRandomValues(new Uint8Array(5000));
  await hostTab.do('send_files', { files: [new File([data], 'a.png')] });
  const { file } = await member.next('file_offered');
  expect(await memberTab.do('accept_file', { fileId: file.fileId })).toBe(true);
  await member.next('file_received');

  // Received files stay after leaving, until they are saved elsewhere.
  await memberTab.do('leave_room', null);
  const stored = { roomCode: ROOM, fileId: file.fileId };
  expect(await memberTab.do('received_files', null)).toEqual([
    { roomCode: ROOM, file, saved: false },
  ]);
  await memberTab.do('mark_saved', { roomCode: ROOM, fileIds: [file.fileId] });
  expect(await memberTab.do('received_files', null)).toEqual([
    { roomCode: ROOM, file, saved: true },
  ]);
  const opened = await memberTab.do('open_received', stored);
  expect(opened?.name).toBe('a.png');
  expect(new Uint8Array((await opened?.arrayBuffer()) ?? [])).toEqual(data);
  const archive = await memberTab.do('zip_received', { roomCode: ROOM, fileIds: [file.fileId] });
  expect(archive?.name).toBe(`QuickQuickSend-${ROOM}.zip`);
  expect(archive?.size).toBeGreaterThan(data.length);
  await memberTab.do('release_received', stored);
  expect(await memberTab.do('received_files', null)).toEqual([]);
  expect(await memberTab.do('open_received', stored)).toBeNull();
  expect(await memberTab.do('zip_received', { roomCode: ROOM, fileIds: [file.fileId] })).toBeNull();
});

it('lets someone in by the shared link', async () => {
  const { relay, host, created } = await hosting();
  await join(relay, { kind: 'link', secret: created.code.secret });
  await host.next('peer_paired');
});

it('approves a personal invite on its own, under the name the host gave', async () => {
  const { relay, host, hostTab } = await hosting();
  const link = await hostTab.do('add_invite', { name: 'Minh', autoApprove: true });
  const { member } = await join(relay, { kind: 'invite', ...link });
  await member.next('approved');
  expect(await host.next('peer_joined')).toMatchObject({ deviceName: 'Minh' });
});

it('leaves approval of a personal invite to the host unless told otherwise', async () => {
  const { relay, host, hostTab } = await hosting();
  const link = await hostTab.do('add_invite', { name: 'Minh', autoApprove: false });
  const { member } = await join(relay, { kind: 'invite', ...link });
  await host.next('peer_paired');
  await new Promise((resolve) => setTimeout(resolve, 20));
  expect(member.events.map((e) => e.type)).not.toContain('approved');
});

it('resumes a saved room with a new code and the old settings', async () => {
  const { host, hostTab, created } = await hosting();
  await hostTab.do('set_shared_code', { enabled: false });
  await hostTab.do('suspend_room', null);
  const reloaded = host.tab();
  expect(await reloaded.do('saved_rooms', null)).toMatchObject([{ roomCode: ROOM, role: 'host' }]);
  const target = { relay: RELAY, roomCode: ROOM, deviceName: 'Host' };
  const { role, code } = await reloaded.do('resume_room', target);
  expect(role).toBe('host');
  expect(code?.enabled).toBe(false);
  expect(code?.secret).not.toBe(created.code.secret);

  await reloaded.do('leave_room', null);
  expect(await reloaded.do('saved_rooms', null)).toEqual([]);
  expect(await reloaded.failure('resume_room', target)).toBe('NO_ROOM');
});

it('forgets a saved room only once the relay has given up the seat', async () => {
  const { host, hostTab } = await hosting();
  expect(await host.next('joined')).toMatchObject({ idleSecondsLeft: 900 });
  await hostTab.do('suspend_room', null);
  const reloaded = host.tab();
  const saved = { relay: RELAY, roomCode: ROOM };
  expect(await reloaded.do('check_saved_room', saved)).toBe('held');
  expect(await reloaded.do('saved_rooms', null)).toMatchObject([
    { limits: { disconnect_grace_seconds: 600 } },
  ]);

  host.seat = 'closed';
  expect(await reloaded.do('check_saved_room', saved)).toBe('closed');
  expect(await reloaded.do('saved_rooms', null)).toEqual([]);
  expect(await reloaded.failure('check_saved_room', saved)).toBe('NO_ROOM');
});

it('closes the room for everybody when the host leaves', async () => {
  const { relay, hostTab, created } = await hosting();
  const { member, memberTab } = await join(relay, { kind: 'pin', pin: created.code.pin });
  await member.next('joined');
  await hostTab.do('leave_room', null);
  expect((await member.next('room_closed')).reason).toBe('closed_by_host');
  expect(await memberTab.do('saved_rooms', null)).toEqual([]);
});

it('closes the room when the host leaves during a lost connection', async () => {
  const { relay, hostTab, created } = await hosting();
  const { member } = await join(relay, { kind: 'pin', pin: created.code.pin });
  await member.next('joined');
  relay.drop(1);
  await hostTab.do('leave_room', null);
  expect((await member.next('room_closed')).reason).toBe('closed_by_host');
});

it('keeps the room while the host is only suspended', async () => {
  const { relay, hostTab, created } = await hosting();
  const { member } = await join(relay, { kind: 'pin', pin: created.code.pin });
  await member.next('joined');
  await hostTab.do('suspend_room', null);
  expect(member.events.map((e) => e.type)).not.toContain('room_closed');
});

it('frees the seat when a member leaves, approved or not', async () => {
  const { relay, host, hostTab, created } = await hosting();
  const { memberTab } = await join(relay, { kind: 'pin', pin: created.code.pin });
  const { peerId } = await host.next('peer_paired');
  await memberTab.do('leave_room', null);
  const left = { peerId, reason: 'left', graceSeconds: 0 };
  expect(await host.next('peer_left')).toMatchObject(left);

  const again = await join(relay, { kind: 'pin', pin: created.code.pin });
  const seen = host.events.length;
  const second = await host.next(
    'peer_paired',
    host.events.findIndex((e) => e.type === 'peer_left'),
  );
  await hostTab.do('approve', { peerId: second.peerId, approved: true });
  await again.member.next('approved');
  await again.memberTab.do('leave_room', null);
  expect((await host.next('peer_left', seen)).peerId).toBe(second.peerId);
});

it('pairs with somebody who joined while the host was away', async () => {
  const { relay, host, hostTab, created } = await hosting();
  const pin = { kind: 'pin', pin: created.code.pin } as const;
  const early = await join(relay, pin);
  const { peerId } = await host.next('peer_paired');
  await hostTab.do('approve', { peerId, approved: true });
  await early.member.next('approved');

  host.online = false;
  relay.drop(1);
  await early.member.next('host_away');
  const { member } = await join(relay, pin);
  await member.next('host_away');
  await early.memberTab.do('leave_room', null);

  const seen = host.events.length;
  host.online = true;
  await member.next('host_back');
  const paired = await host.next('peer_paired', seen);
  // The one that left meanwhile is gone for the host as well.
  expect(await host.next('peer_left', seen)).toMatchObject({ peerId, graceSeconds: 0 });
  await hostTab.do('approve', { peerId: paired.peerId, approved: true });
  await member.next('approved');
  expect(member.events.map((e) => e.type)).not.toContain('pairing_failed');
});

it('keeps a browser to one room at a time, across its tabs', async () => {
  const { host, hostTab } = await hosting();
  const another = { relay: RELAY, roomCode: '7350', deviceName: 'Host' };
  const joining = { ...another, credential: { kind: 'pin', pin: '123456' } } as const;
  const creating = { relay: RELAY, deviceName: 'Host', sharedCode: true };
  const otherTab = host.tab();
  expect(await hostTab.failure('join_room', joining)).toBe('ROOM_OPEN');
  expect(await otherTab.failure('join_room', joining)).toBe('ROOM_IN_USE');
  expect(await otherTab.failure('create_room', creating)).toBe('ROOM_IN_USE');
  expect(host.roomsCreated).toBe(1);

  await hostTab.do('leave_room', null);
  await otherTab.do('join_room', joining);
});

it('can open a room after a failed attempt', async () => {
  const { relay } = await hosting();
  const browser = new Browser(relay);
  const target = { relay: RELAY, roomCode: ROOM, deviceName: 'Lan' };
  const damaged = { kind: 'link', secret: 'not a secret' } as const;
  expect(await browser.tab().failure('join_room', { ...target, credential: damaged })).toBe(
    'BAD_LINK',
  );
  await browser.tab().do('join_room', { ...target, credential: { kind: 'pin', pin: '123456' } });
});

it('refuses commands that do not apply', async () => {
  const { relay, created } = await hosting();
  const tab = new Browser(relay).tab();
  expect(await tab.failure('accept_file', { fileId: '00'.repeat(16) as never })).toBe('NO_ROOM');
  const damaged = { kind: 'link', secret: 'not a secret' } as const;
  const target = { relay: RELAY, roomCode: ROOM, deviceName: 'Lan' };
  expect(await tab.failure('join_room', { ...target, credential: damaged })).toBe('BAD_LINK');

  const { memberTab } = await join(relay, { kind: 'pin', pin: created.code.pin });
  expect(await memberTab.failure('lock_room', { locked: true })).toBe('NO_ROOM');
});

it('answers every command when the worker cannot start or crashes', async () => {
  const { main, worker } = workerPorts();
  serve(worker, Promise.reject(new Error('no OPFS')));
  const tab = new Tab(new SessionClient(main));
  expect(await tab.failure('saved_rooms', null)).toBe('UNSUPPORTED');

  worker.onmessage = null;
  const waiting = tab.failure('saved_rooms', null);
  main.onerror?.(new Event('error') as ErrorEvent);
  expect(await waiting).toBe('INTERNAL');
  expect(await tab.failure('saved_rooms', null)).toBe('INTERNAL');
});
