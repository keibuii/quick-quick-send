// REST calls to the relay (docs/design/09-api-and-data-flow.md §2).

import * as v from 'valibot';

import { err, ok, type Result } from '../../lib/result';
import {
  errorCodeSchema,
  limitsSchema,
  sendPolicySchema,
  type ErrorCode,
  type SendPolicy,
} from '../protocol';

const roomCreatedSchema = v.object({
  room_code: v.string(),
  host_token: v.string(),
  expires_at: v.string(),
  endpoints: v.object({ ws: v.string(), wt: v.optional(v.string()) }),
  wt_mode: v.picklist(['off', 'opt_in', 'auto']),
  send_policy: sendPolicySchema,
  limits: limitsSchema,
});

const limitsResponseSchema = v.object({
  ...limitsSchema.entries,
  protocol_versions: v.array(v.number()),
});

const seatResponseSchema = v.object({ seat: v.picklist(['held', 'lost', 'closed']) });

/** The app waits for this answer before it shows anything. */
const SEAT_TIMEOUT_MS = 3000;

const apiErrorSchema = v.object({
  code: errorCodeSchema,
  message: v.string(),
  retry_after: v.optional(v.number()),
});

export type RoomCreated = v.InferOutput<typeof roomCreatedSchema>;
export type LimitsResponse = v.InferOutput<typeof limitsResponseSchema>;

/** `lost`: the room is open, but this device was away for too long. */
export type SeatState = v.InferOutput<typeof seatResponseSchema>['seat'];

/** A relay error code, or the request never got a usable answer. */
export type ApiFailure =
  | { code: ErrorCode; message: string; retryAfter?: number }
  | { code: 'NETWORK' | 'BAD_RESPONSE'; message: string };

export function createRoom(
  apiBase: string,
  request: { send_policy?: SendPolicy; shared_code?: boolean },
  fetchFn: typeof fetch = fetch,
): Promise<Result<RoomCreated, ApiFailure>> {
  return call(fetchFn, `${apiBase}/api/v1/rooms`, post(request), roomCreatedSchema);
}

export function fetchLimits(
  apiBase: string,
  fetchFn: typeof fetch = fetch,
): Promise<Result<LimitsResponse, ApiFailure>> {
  return call(fetchFn, `${apiBase}/api/v1/limits`, { method: 'GET' }, limitsResponseSchema);
}

/** Whether a seat is still kept; asking does not take it up again. */
export async function checkSeat(
  apiBase: string,
  roomCode: string,
  sessionToken: string,
  fetchFn: typeof fetch = fetch,
): Promise<Result<SeatState, ApiFailure>> {
  const url = `${apiBase}/api/v1/rooms/${encodeURIComponent(roomCode)}/seat`;
  const init = {
    ...post({ session_token: sessionToken }),
    signal: AbortSignal.timeout(SEAT_TIMEOUT_MS),
  };
  const reply = await call(fetchFn, url, init, seatResponseSchema);
  return reply.ok ? ok(reply.value.seat) : reply;
}

function post(body: object): RequestInit {
  return {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  };
}

async function call<T>(
  fetchFn: typeof fetch,
  url: string,
  init: RequestInit,
  schema: v.GenericSchema<unknown, T>,
): Promise<Result<T, ApiFailure>> {
  let response: Response;
  let body: unknown;
  try {
    response = await fetchFn(url, { ...init, credentials: 'omit', referrerPolicy: 'no-referrer' });
    body = await response.json();
  } catch {
    return err({ code: 'NETWORK', message: 'relay unreachable' });
  }
  if (!response.ok) {
    const failure = v.safeParse(apiErrorSchema, body);
    if (!failure.success) {
      return err({ code: 'BAD_RESPONSE', message: `HTTP ${String(response.status)}` });
    }
    const { code, message, retry_after } = failure.output;
    return err(
      retry_after === undefined ? { code, message } : { code, message, retryAfter: retry_after },
    );
  }
  const parsed = v.safeParse(schema, body);
  return parsed.success
    ? ok(parsed.output)
    : err({ code: 'BAD_RESPONSE', message: 'unexpected body' });
}
