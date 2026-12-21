// JSON control message schemas (docs/design/09-api-and-data-flow.md §5.1).
// Mirrors crates/qqs-protocol/src/control.rs: unknown fields are ignored,
// absent optional fields are omitted, field names follow the wire.

import * as v from 'valibot';

import { cleanDeviceName } from '../../lib/device-name';

import { parseFileId, type FileId } from './binary';
import type { MSG_TYPES, MsgTypeName } from './msg-type';

/** Message types whose payload is JSON: exactly the keys of CONTROL_SCHEMAS. */
type JsonTypeName = {
  [K in MsgTypeName]: (typeof MSG_TYPES)[K]['kind'] extends 'json' ? K : never;
}[MsgTypeName];

const U8_MAX = 0xff;
const U32_MAX = 0xffff_ffff;

const u8 = v.pipe(v.number(), v.integer(), v.minValue(0), v.maxValue(U8_MAX));
const u32 = v.pipe(v.number(), v.integer(), v.minValue(0), v.maxValue(U32_MAX));
/** u64 on the wire; JavaScript numbers hold sizes up to 2^53 exactly. */
const u64 = v.pipe(v.number(), v.safeInteger(), v.minValue(0));

const fileId = v.pipe(
  v.string(),
  v.check((s) => parseFileId(s) !== null, 'file_id must be 32 lowercase hex characters'),
  v.transform((s) => s as FileId),
);

/** Half-open `[start, end)`, sorted and merged (adjacent ranges must be joined). */
const chunkRanges = v.pipe(
  v.array(v.tuple([u32, u32])),
  v.check(areSortedAndMerged, 'ranges must be non-empty, sorted and merged'),
);

function areSortedAndMerged(ranges: [number, number][]): boolean {
  let previousEnd = -1;
  for (const [start, end] of ranges) {
    if (start >= end || start <= previousEnd) {
      return false;
    }
    previousEnd = end;
  }
  return true;
}

export const ERROR_CODES = [
  'FILE_TOO_LARGE',
  'TOO_MANY_FILES',
  'ROOM_QUOTA_EXCEEDED',
  'ROOM_FULL',
  'ROOM_LOCKED',
  'IP_QUOTA_EXCEEDED',
  'RATE_LIMITED',
  'SERVER_BUSY',
  'BUDGET_EXHAUSTED',
  'PROTOCOL_VIOLATION',
  'ORIGIN_NOT_ALLOWED',
  'INVITE_INVALID',
  'POLICY_VIOLATION',
  'POLICY_NOT_SUPPORTED',
] as const;

/** A code added by a newer peer reads as `UNKNOWN` instead of failing. */
export type ErrorCode = (typeof ERROR_CODES)[number] | 'UNKNOWN';

export const errorCodeSchema = v.pipe(
  v.string(),
  v.transform((s): ErrorCode =>
    (ERROR_CODES as readonly string[]).includes(s) ? (s as ErrorCode) : 'UNKNOWN',
  ),
);

const role = v.picklist(['host', 'member']);
export const sendPolicySchema = v.picklist(['host_only', 'host_and_members', 'mesh']);

/** The relay is not trusted: limits it could use to make us allocate are bounded. */
const CHUNK_SIZE_MAX = 4 * 1024 * 1024;
const FILES_PER_ROOM_MAX = 1000;
const RECEIVERS_MAX = 64;

export const limitsSchema = v.object({
  mode: v.picklist(['normal', 'saver', 'paused']),
  max_file_size: u64,
  max_files_per_room: v.pipe(u32, v.maxValue(FILES_PER_ROOM_MAX)),
  max_room_upload: u64,
  max_receivers: v.pipe(u32, v.maxValue(RECEIVERS_MAX)),
  chunk_size: v.pipe(u32, v.minValue(1), v.maxValue(CHUNK_SIZE_MAX)),
  idle_ttl_seconds: u32,
  disconnect_grace_seconds: u32,
});

const ping = v.object({ ts: u64 });

const fileAnnounce = v.pipe(
  v.object({
    file_id: fileId,
    size: u64,
    chunk_size: u32,
    total_chunks: u32,
    targets: v.pipe(v.array(u32), v.minLength(1, 'targets is empty')),
  }),
  v.check(
    (m) => m.chunk_size > 0 && chunkCount(m.size, m.chunk_size) === BigInt(m.total_chunks),
    'total_chunks does not match size / chunk_size',
  ),
);

function chunkCount(size: number, chunkSize: number): bigint {
  const big = BigInt(chunkSize);
  return (BigInt(size) + big - 1n) / big;
}

const joinRoom = v.pipe(
  v.object({
    room_code: v.string(),
    role,
    device_name: v.string(),
    host_token: v.optional(v.string()),
    invite_id: v.optional(v.string()),
    session_token: v.optional(v.string()),
  }),
  v.check(
    (m) => m.role !== 'host' || m.host_token !== undefined,
    'host_token is required for host',
  ),
);

/** One schema per JSON message type. */
export const CONTROL_SCHEMAS = {
  HELLO: v.object({
    protocol_version: u8,
    capabilities: v.array(v.string()),
    client: v.optional(v.string()),
    server: v.optional(v.string()),
  }),
  JOIN_ROOM: joinRoom,
  ROOM_JOINED: v.object({
    peer_id: u32,
    session_token: v.string(),
    limits: limitsSchema,
    send_policy: sendPolicySchema,
    members: v.optional(v.array(u32)),
    idle_seconds_left: v.optional(u32),
  }),
  PEER_JOINED: v.object({
    peer_id: u32,
    // Typed by a stranger; the relay cleans it too, but it is not trusted.
    device_name: v.pipe(v.string(), v.transform(cleanDeviceName)),
    invite_id: v.optional(v.string()),
    reconnect: v.boolean(),
  }),
  PEER_LEFT: v.object({
    peer_id: u32,
    reason: v.picklist(['left', 'disconnected', 'kicked']),
    grace_seconds: u32,
  }),
  PEER_APPROVE: v.object({ approved: v.boolean() }),
  KICK: v.object({ peer_id: u32, reason: v.optional(v.string()) }),
  LOCK_ROOM: v.object({ locked: v.boolean() }),
  ROOM_CLOSED: v.object({
    reason: v.picklist(['host_left', 'expired', 'quota', 'closed_by_host']),
  }),
  INVITE_UPDATE: v.object({
    add: v.optional(v.array(v.string())),
    remove: v.optional(v.array(v.string())),
    shared_code: v.optional(v.boolean()),
  }),
  CLOSE_ROOM: v.object({}),
  LEAVE_ROOM: v.object({}),
  PING: ping,
  PONG: ping,
  FILE_ANNOUNCE: fileAnnounce,
  FILE_ANNOUNCE_ACK: v.object({
    file_id: fileId,
    ok: v.boolean(),
    code: v.optional(errorCodeSchema),
    message: v.optional(v.string()),
  }),
  FILE_ACCEPT: v.object({ file_id: fileId }),
  FILE_REJECT: v.object({
    file_id: fileId,
    reason: v.picklist(['user', 'insufficient_storage', 'unsupported']),
  }),
  CHUNK_ACK: v.object({ file_id: fileId, ranges: chunkRanges }),
  RESUME_REQUEST: v.object({ file_id: fileId, missing: chunkRanges }),
  FILE_VERIFIED: v.object({ file_id: fileId, ok: v.boolean() }),
  CANCEL: v.object({ file_id: v.optional(fileId), reason: v.string() }),
  ERROR: v.object({
    code: errorCodeSchema,
    message: v.string(),
    file_id: v.optional(fileId),
    retry_after: v.optional(u32),
  }),
} as const satisfies Record<JsonTypeName, v.GenericSchema>;

/** `limits` of ROOM_JOINED and GET /api/v1/limits. */
export type Limits = v.InferOutput<typeof limitsSchema>;
export type SendPolicy = v.InferOutput<typeof sendPolicySchema>;

export type ControlType = keyof typeof CONTROL_SCHEMAS;
export type ControlBody<T extends ControlType> = v.InferOutput<(typeof CONTROL_SCHEMAS)[T]>;

/** A JSON control message, discriminated by its header type. */
export type ControlMessage = { [T in ControlType]: { type: T; body: ControlBody<T> } }[ControlType];
