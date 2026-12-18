// PAKE pairing between the host and one member (docs/design/02-room-model.md,
// crypto-spec §2-§3). The member speaks first:
//   member → host: PAKE_MSG (mode ‖ spake2)
//   host → member: PAKE_MSG (spake2), KEY_CONFIRM (host)
//   member → host: KEY_CONFIRM (member)
// Both ends then show the same 4 SAS emoji; the host approves.

import { equalBytes, utf8, type Bytes } from '../../lib/bytes';
import { err, ok, type Result } from '../../lib/result';
import {
  derivePairKeys,
  keyConfirm,
  memberPakePayload,
  PAKE_MODE,
  pairingContext,
  parseMemberPakePayload,
  sasEmoji,
  startPake,
  transcript,
  verifyKeyConfirm,
  type PairKeys,
  type PakeExchange,
  type PakeMode,
} from '../crypto';
import type { Message } from '../protocol';

export type PairingError =
  /** Not a valid PAKE_MSG, or a message out of order. */
  | 'bad_message'
  /** The member used the shared code while the host turned it off. */
  | 'shared_code_disabled'
  /** The PIN was guessed wrong too often: only links still work. */
  | 'pin_exhausted'
  /** The member claims an invite the host does not have. */
  | 'unknown_invite'
  /** KEY_CONFIRM did not match: wrong PIN / secret, or someone in the middle. */
  | 'confirm_failed';

/** A finished pairing: the pair key for MANIFEST / KEY_WRAP, and the SAS to compare. */
export interface Paired {
  pairKey: CryptoKey;
  sas: string[];
  mode: PakeMode;
}

/** What the host knows; secrets never leave this device. */
export interface HostSecrets {
  pin: string;
  roomSecret: Bytes;
  sharedCodeEnabled: boolean;
  inviteSecret(inviteId: string): Bytes | undefined;
  /** Answering a PIN pairing tells the other end whether its guess was right. */
  takePinGuess(): boolean;
  /** The guess was right. */
  returnPinGuess(): void;
}

interface PeerRef {
  roomCode: string;
  /** The member's peer_id (part of the context, so each pairing is distinct). */
  peerId: number;
  /** From PEER_JOINED; `null` when the member used the shared code. */
  inviteId: string | null;
}

/** Host side of one pairing. Single use. */
export class HostPairing {
  private keys: PairKeys | null = null;
  private hash: Bytes | null = null;
  private mode: PakeMode | null = null;
  private answered: Bytes | null = null;

  constructor(
    private readonly peer: PeerRef,
    private readonly secrets: HostSecrets,
  ) {}

  /** The member's PAKE_MSG; on success the host's PAKE_MSG and KEY_CONFIRM go back. */
  async onPakeMsg(payload: Bytes): Promise<Result<Message[], PairingError>> {
    if (this.answered !== null && equalBytes(this.answered, payload)) {
      // Repeated because the member could not know that it arrived.
      return ok([]);
    }
    const parsed = parseMemberPakePayload(payload);
    if (parsed === null || this.keys !== null) {
      return err('bad_message');
    }
    const password = this.password(parsed.mode);
    if (!password.ok) {
      return password;
    }
    const pake = startPake('host', password.value);
    const kPake = pake.finish(parsed.message);
    if (!kPake.ok) {
      return err('bad_message');
    }
    const context = pairingContext(this.peer.roomCode, this.peer.peerId, this.peer.inviteId ?? '');
    this.keys = await derivePairKeys(kPake.value, context);
    this.hash = await transcript(context, pake.message, payload);
    this.mode = parsed.mode;
    this.answered = payload;
    const mac = await keyConfirm(this.keys.confirmHost, this.hash);
    return ok([
      { type: 'PAKE_MSG', body: { raw: pake.message } },
      { type: 'KEY_CONFIRM', body: { mac } },
    ]);
  }

  /** The member's KEY_CONFIRM; a failure counts towards `max_pake_failures`. */
  async onKeyConfirm(mac: Bytes): Promise<Result<Paired, PairingError>> {
    const { keys, hash, mode } = this;
    if (keys === null || hash === null || mode === null) {
      return err('bad_message');
    }
    if (!(await verifyKeyConfirm(keys.confirmMember, hash, mac))) {
      return err('confirm_failed');
    }
    if (mode === PAKE_MODE.pin) {
      this.secrets.returnPinGuess();
    }
    return ok({ pairKey: keys.pairKey, sas: sasEmoji(keys.sasSeed), mode });
  }

  private password(mode: PakeMode): Result<Bytes, PairingError> {
    if (mode === PAKE_MODE.invite) {
      const secret =
        this.peer.inviteId === null ? undefined : this.secrets.inviteSecret(this.peer.inviteId);
      return secret === undefined ? err('unknown_invite') : ok(secret);
    }
    if (this.peer.inviteId !== null) {
      return err('bad_message');
    }
    if (!this.secrets.sharedCodeEnabled) {
      return err('shared_code_disabled');
    }
    if (mode === PAKE_MODE.roomSecret) {
      return ok(this.secrets.roomSecret);
    }
    return this.secrets.takePinGuess() ? ok(utf8(this.secrets.pin)) : err('pin_exhausted');
  }
}

/** Member side of the pairing with the host. Single use. */
export class MemberPairing {
  private readonly pake: PakeExchange;
  private readonly payload: Bytes;
  private keys: PairKeys | null = null;
  private hash: Bytes | null = null;

  /** `peerId` is this member's own id from ROOM_JOINED. */
  constructor(
    private readonly peer: PeerRef,
    private readonly mode: PakeMode,
    password: Bytes,
  ) {
    this.pake = startPake('member', password);
    this.payload = memberPakePayload(mode, this.pake.message);
  }

  /** The host answered, so its side of this pairing exists. */
  get answered(): boolean {
    return this.keys !== null;
  }

  /** The first message, to the host; may be repeated until answered. */
  start(): Message {
    return { type: 'PAKE_MSG', body: { raw: this.payload } };
  }

  async onPakeMsg(hostMessage: Bytes): Promise<Result<void, PairingError>> {
    const kPake = this.keys === null ? this.pake.finish(hostMessage) : err('bad_message' as const);
    if (!kPake.ok) {
      return err('bad_message');
    }
    const context = pairingContext(this.peer.roomCode, this.peer.peerId, this.peer.inviteId ?? '');
    this.keys = await derivePairKeys(kPake.value, context);
    this.hash = await transcript(context, hostMessage, this.payload);
    return ok(undefined);
  }

  /** The host's KEY_CONFIRM; on success our KEY_CONFIRM goes back and the SAS can be shown. */
  async onKeyConfirm(
    mac: Bytes,
  ): Promise<Result<{ reply: Message; paired: Paired }, PairingError>> {
    const { keys, hash } = this;
    if (keys === null || hash === null) {
      return err('bad_message');
    }
    if (!(await verifyKeyConfirm(keys.confirmHost, hash, mac))) {
      return err('confirm_failed');
    }
    const reply: Message = {
      type: 'KEY_CONFIRM',
      body: { mac: await keyConfirm(keys.confirmMember, hash) },
    };
    return ok({
      reply,
      paired: { pairKey: keys.pairKey, sas: sasEmoji(keys.sasSeed), mode: this.mode },
    });
  }
}
