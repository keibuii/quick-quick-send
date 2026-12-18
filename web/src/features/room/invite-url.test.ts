import { describe, expect, it } from 'vitest';

import { formatCode, parseCode, parseRoomUrl, roomUrl, type RoomTarget } from './invite-url';

const ORIGIN = 'https://app.example';

describe('room links', () => {
  it.each<RoomTarget>([
    { roomCode: '4821', credential: { kind: 'link', secret: 'c2VjcmV0' } },
    { roomCode: '0007', credential: { kind: 'invite', inviteId: 'k3Zp9q', secret: 'x-_y' } },
  ])('survive a round trip', (target) => {
    expect(parseRoomUrl(roomUrl(ORIGIN, target))).toEqual(target);
  });

  it('keep the secret in the fragment, which is never sent', () => {
    const credential = { kind: 'link' as const, secret: 'c2VjcmV0' };
    const url = new URL(roomUrl(ORIGIN, { roomCode: '4821', credential }));
    expect(url.pathname + url.search).toBe('/r/4821');
    expect(url.hash).toBe('#k=c2VjcmV0');
  });

  it.each([
    'hello',
    `${ORIGIN}/`,
    `${ORIGIN}/r/4821`,
    `${ORIGIN}/r/48#k=abc`,
    `${ORIGIN}/x/4821#k=abc`,
  ])('rejects %s', (text) => {
    expect(parseRoomUrl(text)).toBeNull();
  });
});

describe('typed codes', () => {
  it('are grouped as on the host screen', () => {
    expect(formatCode('48')).toBe('48');
    expect(formatCode('4821 9135')).toBe('4821-9135');
    expect(formatCode('4821-913507999')).toBe('4821-913507');
  });

  it('are used only when complete', () => {
    expect(parseCode('4821-91350')).toBeNull();
    expect(parseCode('4821-913507')).toEqual({
      roomCode: '4821',
      credential: { kind: 'pin', pin: '913507' },
    });
  });
});
