// PAKE pairing between the host and one member (docs/design/02-room-model.md,
// crypto-spec §2-§3). The host commits to its SPAKE2 message before it sees
// the member's, so neither side can try messages until the SAS suits it
// (ADR-0012):
//   member → host: PAKE_MSG (mode)
//   host → member: PAKE_MSG (commit)
//   member → host: PAKE_MSG (spake2)
//   host → member: PAKE_MSG (spake2), KEY_CONFIRM (host)
//   member → host: KEY_CONFIRM (member)
// Both ends then show the same 4 SAS emoji; the host approves.

import { equalBytes, utf8, type Bytes } from '../../lib/bytes';
import { err, ok, type Result } from '../../lib/result';
import {
  derivePairKeys,
  keyConfirm,
  PAKE_COMMIT_LEN,
  PAKE_MODE,
  pairingContext,
  pakeCommitment,
  pakeRequest,
  parsePakeRequest,
  sasEmoji,
  SPAKE2_MESSAGE_LEN,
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
  private request: Bytes | null = null;
  private exchange: { pake: PakeExchange; context: Bytes; commit: Bytes } | null = null;
  private spake2Member: Bytes | null = null;
  private keys: PairKeys | null = null;
  private hash: Bytes | null = null;
  private mode: PakeMode | null = null;

  constructor(
    private readonly peer: PeerRef,
    private readonly secrets: HostSecrets,
  ) {}

  /** The member's next PAKE_MSG; the host's answer goes back. */
  async onPakeMsg(payload: Bytes): Promise<Result<Message[], PairingError>> {
    if (this.isRepeat(payload)) {
      // Sent again because the member could not know that it arrived.
      return ok([]);
    }
    return this.exchange === null ? this.commit(payload) : this.reveal(payload);
  }

  /** The pairing request: pick the password, commit to our SPAKE2 message. */
  private async commit(payload: Bytes): Promise<Result<Message[], PairingError>> {
    const mode = parsePakeRequest(payload);
    if (mode === null) {
      return err('bad_message');
    }
    const password = this.password(mode);
    if (!password.ok) {
      return password;
    }
    const pake = startPake('host', password.value);
    const context = pairingContext(this.peer.roomCode, this.peer.peerId, this.peer.inviteId ?? '');
    const commit = await pakeCommitment(context, pake.message);
    this.request = payload;
    this.mode = mode;
    this.exchange = { pake, context, commit };
    return ok([{ type: 'PAKE_MSG', body: { raw: commit } }]);
  }

  /** The member's SPAKE2 message: answer with ours and KEY_CONFIRM. */
  private async reveal(payload: Bytes): Promise<Result<Message[], PairingError>> {
    const { exchange, mode } = this;
    if (exchange === null || mode === null || this.keys !== null) {
      return err('bad_message');
    }
    const kPake =
      payload.length === SPAKE2_MESSAGE_LEN ? exchange.pake.finish(payload) : err('bad_message');
    if (!kPake.ok) {
      return err('bad_message');
    }
    const { pake, context, commit } = exchange;
    this.spake2Member = payload;
    this.keys = await derivePairKeys(kPake.value, context);
    const messages = { mode, commit, spake2Member: payload, spake2Host: pake.message };
    this.hash = await transcript(context, messages);
    const mac = await keyConfirm(this.keys.confirmHost, this.hash);
    return ok([
      { type: 'PAKE_MSG', body: { raw: pake.message } },
      { type: 'KEY_CONFIRM', body: { mac } },
    ]);
  }

  private isRepeat(payload: Bytes): boolean {
    return [this.request, this.spake2Member].some(
      (sent) => sent !== null && equalBytes(sent, payload),
    );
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
  private readonly context: Bytes;
  private commit: Bytes | null = null;
  private keys: PairKeys | null = null;
  private hash: Bytes | null = null;

  /** `peerId` is this member's own id from ROOM_JOINED. */
  constructor(
    peer: PeerRef,
    private readonly mode: PakeMode,
    password: Bytes,
  ) {
    this.pake = startPake('member', password);
    this.context = pairingContext(peer.roomCode, peer.peerId, peer.inviteId ?? '');
  }

  /** The host answered, so its side of this pairing exists. */
  get answered(): boolean {
    return this.commit !== null;
  }

  /** The pairing request, to the host; may be repeated until answered. */
  start(): Message {
    return { type: 'PAKE_MSG', body: { raw: pakeRequest(this.mode) } };
  }

  /** The host's commitment, then its SPAKE2 message; a reply may go back. */
  async onPakeMsg(raw: Bytes): Promise<Result<Message | null, PairingError>> {
    if (this.commit === null) {
      if (raw.length !== PAKE_COMMIT_LEN) {
        return err('bad_message');
      }
      this.commit = raw;
      return ok({ type: 'PAKE_MSG', body: { raw: this.pake.message } });
    }
    const opens =
      this.keys === null &&
      raw.length === SPAKE2_MESSAGE_LEN &&
      equalBytes(await pakeCommitment(this.context, raw), this.commit);
    const kPake = opens ? this.pake.finish(raw) : err('bad_message' as const);
    if (!kPake.ok) {
      return err('bad_message');
    }
    this.keys = await derivePairKeys(kPake.value, this.context);
    const messages = {
      mode: this.mode,
      commit: this.commit,
      spake2Member: this.pake.message,
      spake2Host: raw,
    };
    this.hash = await transcript(this.context, messages);
    return ok(null);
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
