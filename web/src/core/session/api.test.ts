import { describe, expect, it } from 'vitest';

import { createRoom } from './api';
import { TEST_LIMITS } from './session.fixture';

const BASE = 'https://relay.example';

function fakeFetch(status: number, body: unknown): typeof fetch {
  return () => Promise.resolve(new Response(JSON.stringify(body), { status }));
}

describe('createRoom', () => {
  it('returns the validated room', async () => {
    const room = {
      room_code: '4821',
      host_token: 't',
      expires_at: '2026-12-18T12:00:00Z',
      endpoints: { ws: 'wss://relay.example/v1/ws' },
      wt_mode: 'off',
      send_policy: 'host_and_members',
      limits: TEST_LIMITS,
    };
    const result = await createRoom(BASE, {}, fakeFetch(201, room));
    expect(result).toEqual({ ok: true, value: room });
  });

  it('passes the relay error code and retry delay through', async () => {
    const body = { code: 'ROOM_QUOTA_EXCEEDED', message: 'too many rooms', retry_after: 30 };
    expect(await createRoom(BASE, {}, fakeFetch(429, body))).toEqual({
      ok: false,
      error: { code: 'ROOM_QUOTA_EXCEEDED', message: 'too many rooms', retryAfter: 30 },
    });
  });

  it('reports an unusable answer instead of trusting it', async () => {
    const result = await createRoom(BASE, {}, fakeFetch(201, { room_code: 4821 }));
    expect(result).toMatchObject({ ok: false, error: { code: 'BAD_RESPONSE' } });
    const down: typeof fetch = () => Promise.reject(new TypeError('offline'));
    expect(await createRoom(BASE, {}, down)).toMatchObject({
      ok: false,
      error: { code: 'NETWORK' },
    });
  });
});
