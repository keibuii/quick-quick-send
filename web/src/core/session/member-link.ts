// The member's side of pairing and approval with the host (peer 1).

import type { Bytes } from '../../lib/bytes';
import type { PakeMode } from '../crypto';
import type { Message } from '../protocol';
import type { RoomEvent } from './events';
import { MemberPairing, type PairingError } from './pairing';

export const HOST_PEER_ID = 1;

export type LinkState = 'pairing' | 'waiting_approval' | 'approved' | 'failed';

export interface MemberLinkDeps {
  roomCode: string;
  inviteId: string | null;
  mode: PakeMode;
  /** PIN (ASCII) or the secret from the link fragment; kept only in memory. */
  password: Bytes;
  send(peerId: number, message: Message): Promise<void>;
  emit(event: RoomEvent): void;
}

export class MemberLink {
  private pairing: MemberPairing | null = null;
  private pairKey: CryptoKey | null = null;
  private state: LinkState = 'pairing';

  constructor(private readonly deps: MemberLinkDeps) {}

  /** Approved before a reload: the key is known, no pairing needed. */
  restore(pairKey: CryptoKey): void {
    this.pairKey = pairKey;
    this.state = 'approved';
  }

  get linkState(): LinkState {
    return this.state;
  }

  /** The host's pair key once approved. */
  hostPairKey(): CryptoKey | undefined {
    return this.state === 'approved' ? (this.pairKey ?? undefined) : undefined;
  }

  /** After every ROOM_JOINED: pairs, unless already approved (the key is kept) or failed. */
  async start(ownPeerId: number): Promise<void> {
    if (this.state === 'approved' || this.state === 'failed') {
      return;
    }
    this.state = 'pairing';
    const { roomCode, inviteId, mode, password } = this.deps;
    this.pairing = new MemberPairing({ roomCode, peerId: ownPeerId, inviteId }, mode, password);
    await this.deps.send(HOST_PEER_ID, this.pairing.start());
  }

  /**
   * The host is back and starts over with everyone not approved. If it never
   * answered, the same message goes again: the first one may still arrive.
   */
  async onHostBack(ownPeerId: number): Promise<void> {
    if (this.pairing?.answered === false) {
      await this.deps.send(HOST_PEER_ID, this.pairing.start());
    } else {
      await this.start(ownPeerId);
    }
  }

  async onPakeMsg(from: number, raw: Bytes): Promise<void> {
    if (from !== HOST_PEER_ID || this.pairing === null) {
      return;
    }
    const result = await this.pairing.onPakeMsg(raw);
    if (!result.ok) {
      this.fail(result.error);
    } else if (result.value !== null) {
      await this.deps.send(HOST_PEER_ID, result.value);
    }
  }

  async onKeyConfirm(from: number, mac: Bytes): Promise<void> {
    if (from !== HOST_PEER_ID || this.pairing === null) {
      return;
    }
    const result = await this.pairing.onKeyConfirm(mac);
    if (!result.ok) {
      // Most likely a mistyped PIN: say so and send nothing more.
      this.fail(result.error);
      return;
    }
    this.pairing = null;
    this.pairKey = result.value.paired.pairKey;
    this.state = 'waiting_approval';
    await this.deps.send(HOST_PEER_ID, result.value.reply);
    this.deps.emit({ type: 'paired', sas: result.value.paired.sas });
  }

  /** PEER_APPROVE from the host; `false` means this seat is gone. */
  onApprove(approved: boolean): void {
    // `pairKey` alone is enough: after a reconnect the host may repeat an
    // approval we lost, while we were about to pair again.
    if (this.state === 'approved' || this.state === 'failed' || this.pairKey === null) {
      return;
    }
    this.pairing = null;
    this.state = approved ? 'approved' : 'failed';
    this.deps.emit({ type: approved ? 'approved' : 'rejected' });
  }

  private fail(reason: PairingError) {
    this.pairing = null;
    this.state = 'failed';
    this.deps.emit({ type: 'pairing_failed', reason });
  }
}
