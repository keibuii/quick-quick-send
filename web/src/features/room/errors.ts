// What went wrong, in words the user can act on.

import type { CommandFailure } from '../../core/client';
import type { MessageKey } from '../../lib/i18n';

export interface ErrorText {
  title: MessageKey;
  text: MessageKey;
}

type Topic =
  Extract<MessageKey, `error.${string}.text`> extends `${infer Title}.text` ? Title : never;

const TOPICS: Record<CommandFailure['code'], Topic> = {
  ROOM_FULL: 'error.ROOM_FULL',
  ROOM_LOCKED: 'error.ROOM_LOCKED',
  INVITE_INVALID: 'error.INVITE_INVALID',
  FILE_TOO_LARGE: 'error.FILE_TOO_LARGE',
  TOO_MANY_FILES: 'error.TOO_MANY_FILES',
  ROOM_QUOTA_EXCEEDED: 'error.ROOM_QUOTA_EXCEEDED',
  IP_QUOTA_EXCEEDED: 'error.DAILY_LIMIT',
  BUDGET_EXHAUSTED: 'error.DAILY_LIMIT',
  RATE_LIMITED: 'error.BUSY',
  SERVER_BUSY: 'error.BUSY',
  NETWORK: 'error.NETWORK',
  DISCONNECTED: 'error.NETWORK',
  BAD_RESPONSE: 'error.NETWORK',
  ROOM_IN_USE: 'error.ROOM_IN_USE',
  BAD_LINK: 'error.BAD_LINK',
  UNSUPPORTED: 'error.UNSUPPORTED',
  PROTOCOL_VIOLATION: 'error.OTHER',
  ORIGIN_NOT_ALLOWED: 'error.OTHER',
  POLICY_VIOLATION: 'error.OTHER',
  POLICY_NOT_SUPPORTED: 'error.OTHER',
  NO_ROOM: 'error.OTHER',
  ROOM_OPEN: 'error.OTHER',
  INTERNAL: 'error.OTHER',
  UNKNOWN: 'error.OTHER',
};

export function errorText(code: CommandFailure['code']): ErrorText {
  return textOf(TOPICS[code]);
}

/** Codes that have one cause only until a room is entered. */
const ENTRY_TOPICS: Partial<typeof TOPICS> = {
  PROTOCOL_VIOLATION: 'error.NO_SUCH_ROOM',
  // The daily limits of a network stop files, not rooms.
  IP_QUOTA_EXCEEDED: 'error.TOO_MANY_ROOMS',
};

/** For failures to create, join or return to a room. */
export function entryErrorText(code: CommandFailure['code']): ErrorText {
  return textOf(ENTRY_TOPICS[code] ?? TOPICS[code]);
}

function textOf(topic: Topic): ErrorText {
  return { title: topic, text: `${topic}.text` };
}
