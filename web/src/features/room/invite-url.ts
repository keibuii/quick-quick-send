// Links and codes that lead into a room (docs/design/02-room-model.md).
// Secrets stay in the fragment, which browsers never send to a server.

import type { Credential } from '../../core/client';

export interface RoomTarget {
  roomCode: string;
  credential: Credential;
}

const ROOM_DIGITS = 4;
const CODE_DIGITS = 10;

export function roomUrl(origin: string, { roomCode, credential }: RoomTarget): string {
  const url = new URL(`/r/${roomCode}`, origin);
  if (credential.kind === 'invite') {
    url.searchParams.set('i', credential.inviteId);
  }
  if (credential.kind !== 'pin') {
    url.hash = `k=${credential.secret}`;
  }
  return url.href;
}

/** `null` if the text is not a link into a room. */
export function parseRoomUrl(text: string): RoomTarget | null {
  const url = parseUrl(text);
  const roomCode = /^\/r\/(\d{4})\/?$/.exec(url?.pathname ?? '')?.[1];
  const secret = new URLSearchParams(url?.hash.slice(1)).get('k');
  if (url === null || roomCode === undefined || secret === null) {
    return null;
  }
  const inviteId = url.searchParams.get('i');
  return {
    roomCode,
    credential: inviteId === null ? { kind: 'link', secret } : { kind: 'invite', inviteId, secret },
  };
}

/** As shown on the host's screen: `4821-913507`. Anything but digits is dropped. */
export function formatCode(typed: string): string {
  const digits = typed.replace(/\D/g, '').slice(0, CODE_DIGITS);
  return digits.length <= ROOM_DIGITS
    ? digits
    : `${digits.slice(0, ROOM_DIGITS)}-${digits.slice(ROOM_DIGITS)}`;
}

/** `null` until all digits are there. */
export function parseCode(typed: string): RoomTarget | null {
  const digits = typed.replace(/\D/g, '');
  if (digits.length !== CODE_DIGITS) {
    return null;
  }
  return {
    roomCode: digits.slice(0, ROOM_DIGITS),
    credential: { kind: 'pin', pin: digits.slice(ROOM_DIGITS) },
  };
}

function parseUrl(text: string): URL | null {
  try {
    return new URL(text);
  } catch {
    return null;
  }
}
