// Header byte 1 (docs/design/03-wire-protocol.md). Mirrors
// crates/qqs-protocol/src/msg_type.rs; both pass protocol/test-vectors.

/** How a message's payload is encoded, which also fixes the ENCRYPTED flag. */
export type PayloadKind = 'json' | 'binary' | 'encrypted';

export const MSG_TYPES = {
  HELLO: { code: 0x01, kind: 'json' },
  JOIN_ROOM: { code: 0x02, kind: 'json' },
  ROOM_JOINED: { code: 0x03, kind: 'json' },
  PEER_JOINED: { code: 0x04, kind: 'json' },
  PEER_LEFT: { code: 0x05, kind: 'json' },
  PEER_APPROVE: { code: 0x06, kind: 'json' },
  KICK: { code: 0x07, kind: 'json' },
  LOCK_ROOM: { code: 0x08, kind: 'json' },
  ROOM_CLOSED: { code: 0x09, kind: 'json' },
  INVITE_UPDATE: { code: 0x0a, kind: 'json' },
  CLOSE_ROOM: { code: 0x0b, kind: 'json' },
  LEAVE_ROOM: { code: 0x0c, kind: 'json' },
  PING: { code: 0x0e, kind: 'json' },
  PONG: { code: 0x0f, kind: 'json' },
  PAKE_MSG: { code: 0x10, kind: 'binary' },
  KEY_CONFIRM: { code: 0x11, kind: 'binary' },
  IDENTITY_KEY: { code: 0x12, kind: 'encrypted' },
  ROSTER: { code: 0x13, kind: 'encrypted' },
  FILE_ANNOUNCE: { code: 0x20, kind: 'json' },
  MANIFEST: { code: 0x21, kind: 'encrypted' },
  FILE_ACCEPT: { code: 0x22, kind: 'json' },
  FILE_REJECT: { code: 0x23, kind: 'json' },
  KEY_WRAP: { code: 0x24, kind: 'encrypted' },
  DATA_CHUNK: { code: 0x25, kind: 'encrypted' },
  CHUNK_ACK: { code: 0x26, kind: 'json' },
  RESUME_REQUEST: { code: 0x27, kind: 'json' },
  FILE_DONE: { code: 0x28, kind: 'encrypted' },
  FILE_VERIFIED: { code: 0x29, kind: 'json' },
  FILE_ANNOUNCE_ACK: { code: 0x2a, kind: 'json' },
  CANCEL: { code: 0x30, kind: 'json' },
  ERROR: { code: 0x3f, kind: 'json' },
} as const satisfies Record<string, { code: number; kind: PayloadKind }>;

export type MsgTypeName = keyof typeof MSG_TYPES;

const BY_CODE = new Map<number, MsgTypeName>(
  (Object.keys(MSG_TYPES) as MsgTypeName[]).map((name) => [MSG_TYPES[name].code, name]),
);

/** The name for a header code; `null` for codes this version does not know. */
export function msgTypeName(code: number): MsgTypeName | null {
  return BY_CODE.get(code) ?? null;
}

export function isMsgTypeName(name: string): name is MsgTypeName {
  return Object.hasOwn(MSG_TYPES, name);
}

/** Whether the header ENCRYPTED flag must be set; `null` for unknown codes. */
export function requiresEncryptedFlag(code: number): boolean | null {
  const name = msgTypeName(code);
  return name === null ? null : MSG_TYPES[name].kind === 'encrypted';
}
