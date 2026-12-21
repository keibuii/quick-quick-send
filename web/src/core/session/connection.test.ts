import { describe, expect, it } from 'vitest';

import { ok } from '../../lib/result';
import { RoomConnection } from './connection';
import type { RoomEvent } from './events';
import type { Inbound } from './inbound';
import { relayHandshake, ScriptedTransport } from './session.fixture';

const REQUEST = { room_code: '4821', role: 'member' as const, device_name: 'Lan' };

function setup(script: (t: ScriptedTransport, attempt: number) => void) {
  const transports: ScriptedTransport[] = [];
  const events: RoomEvent[] = [];
  const inbound: Inbound[] = [];
  const request: {
    room_code: string;
    role: 'member';
    device_name: string;
    session_token?: string;
  } = {
    ...REQUEST,
  };
  const connection = new RoomConnection({
    connect: () => {
      const t = new ScriptedTransport();
      script(t, transports.length);
      transports.push(t);
      return Promise.resolve(ok(t));
    },
    request,
    onJoined: () => Promise.resolve(),
    onMessage: (m) => {
      inbound.push(m);
      return Promise.resolve();
    },
    emit: (e) => events.push(e),
    reconnect: { random: () => 0 },
  });
  return { connection, transports, events, inbound, request };
}

const until = async (check: () => boolean) => {
  for (let i = 0; i < 200 && !check(); i++) await new Promise((r) => setTimeout(r, 5));
  expect(check()).toBe(true);
};

describe('RoomConnection', () => {
  it('joins, then hands every frame to the session', async () => {
    const s = setup((t) => {
      relayHandshake(t, 2, 'token-1');
    });
    const done = s.connection.run(new AbortController().signal);
    await until(() => s.events.some((e) => e.type === 'joined'));
    expect(s.events.find((e) => e.type === 'joined')).toMatchObject({
      peerId: 2,
      reconnect: false,
    });
    expect(s.transports[0]?.sent.map((m) => m.message.type)).toEqual(['HELLO', 'JOIN_ROOM']);

    s.transports[0]?.deliver(1, { type: 'PEER_APPROVE', body: { approved: true } });
    await until(() => s.inbound.length === 1);
    expect(s.inbound[0]).toEqual({
      from: 1,
      message: { type: 'PEER_APPROVE', body: { approved: true } },
    });
    await s.connection.send(1, { type: 'PING', body: { ts: 1 } });
    expect(s.transports[0]?.sent.at(-1)).toEqual({
      to: 1,
      message: { type: 'PING', body: { ts: 1 } },
    });

    s.connection.stop();
    await done;
  });

  it('rejoins with the session token after the connection drops', async () => {
    const s = setup((t, attempt) => {
      relayHandshake(t, 2, `token-${String(attempt + 1)}`);
    });
    const done = s.connection.run(new AbortController().signal);
    await until(() => s.events.some((e) => e.type === 'joined'));
    s.transports[0]?.drop();
    await until(() => s.events.filter((e) => e.type === 'joined').length === 2);

    const rejoin = s.transports[1]?.sent.find((m) => m.message.type === 'JOIN_ROOM');
    expect(rejoin?.message.body).toMatchObject({ session_token: 'token-1' });
    expect(s.events.filter((e) => e.type === 'joined').at(-1)).toMatchObject({ reconnect: true });
    expect(s.request.session_token).toBe('token-2');
    s.connection.stop();
    await done;
  });

  it('stops for good when the relay refuses the join', async () => {
    const s = setup((t) => {
      t.onSend = ({ message }) => {
        if (message.type === 'HELLO') {
          t.deliver(0, { type: 'HELLO', body: { protocol_version: 2, capabilities: [] } });
        } else {
          t.deliver(0, { type: 'ERROR', body: { code: 'ROOM_FULL', message: 'full' } });
        }
      };
    });
    await s.connection.run(new AbortController().signal);
    expect(s.events).toContainEqual({ type: 'join_refused', code: 'ROOM_FULL', message: 'full' });
    expect(s.transports).toHaveLength(1);
  });

  it('drops a connection whose handshake went wrong and tries again', async () => {
    const s = setup((t, attempt) => {
      if (attempt > 0) {
        relayHandshake(t, 2, 'token');
        return;
      }
      t.onSend = () => {
        t.deliver(0, { type: 'PONG', body: { ts: 1 } });
      };
    });
    const done = s.connection.run(new AbortController().signal);
    await until(() => s.events.some((e) => e.type === 'joined'));
    expect(s.transports).toHaveLength(2);
    s.connection.stop();
    await done;
  });
});
