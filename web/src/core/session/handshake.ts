// HELLO then JOIN_ROOM on a fresh connection (docs/design/03-wire-protocol.md).

import type { Bytes } from '../../lib/bytes';
import { err, ok, type Result } from '../../lib/result';
import {
  encodeFrame,
  encodeMessage,
  PROTOCOL_VERSION,
  type ControlBody,
  type ErrorCode,
  type Limits,
  type Message,
  type SendPolicy,
} from '../protocol';
import type { Transport } from '../transport';
import { decodeInbound, PRE_JOIN_LIMITS } from './inbound';

export const CAPABILITIES = ['ws', 'resume', 'invites', 'member-send'];

export type JoinRequest = ControlBody<'JOIN_ROOM'>;

export interface Joined {
  peerId: number;
  sessionToken: string;
  limits: Limits;
  sendPolicy: SendPolicy;
  /** Host only: members that still hold a seat. */
  members?: number[];
  /** Host only: until the room closes, while nobody has entered it. */
  idleSecondsLeft?: number;
}

export type JoinFailure =
  | { kind: 'refused'; code: ErrorCode; message: string; retryAfter?: number }
  | { kind: 'closed' }
  | { kind: 'protocol' };

export function sendMessage(transport: Transport, peerId: number, message: Message) {
  return transport.sendControl(encodeFrame(encodeMessage(peerId, message)));
}

/** Runs the handshake on `frames`, which the caller keeps reading afterwards. */
export async function join(
  transport: Transport,
  frames: AsyncIterator<Bytes, unknown>,
  request: JoinRequest,
): Promise<Result<Joined, JoinFailure>> {
  try {
    const hello = {
      protocol_version: PROTOCOL_VERSION,
      capabilities: CAPABILITIES,
      client: 'qqs-web',
    };
    await sendMessage(transport, 0, { type: 'HELLO', body: hello });
    const reply = await next(frames);
    if (reply?.type !== 'HELLO') {
      return failure(reply);
    }
    await sendMessage(transport, 0, { type: 'JOIN_ROOM', body: request });
    const joined = await next(frames);
    if (joined?.type !== 'ROOM_JOINED') {
      return failure(joined);
    }
    const { peer_id, session_token, limits, send_policy, members, idle_seconds_left } = joined.body;
    return ok({
      peerId: peer_id,
      sessionToken: session_token,
      limits,
      sendPolicy: send_policy,
      ...(members === undefined ? {} : { members }),
      ...(idle_seconds_left === undefined ? {} : { idleSecondsLeft: idle_seconds_left }),
    });
  } catch {
    return err({ kind: 'closed' });
  }
}

async function next(frames: AsyncIterator<Bytes, unknown>): Promise<Message | null | undefined> {
  const result = await frames.next();
  if (result.done === true) {
    return undefined;
  }
  const inbound = decodeInbound(result.value, PRE_JOIN_LIMITS);
  return inbound.ok ? inbound.value.message : null;
}

function failure(message: Message | null | undefined): Result<never, JoinFailure> {
  if (message === undefined) {
    return err({ kind: 'closed' });
  }
  if (message?.type !== 'ERROR') {
    return err({ kind: 'protocol' });
  }
  const { code, message: text, retry_after }: ControlBody<'ERROR'> = message.body;
  const refused = { kind: 'refused' as const, code, message: text };
  return err(retry_after === undefined ? refused : { ...refused, retryAfter: retry_after });
}
