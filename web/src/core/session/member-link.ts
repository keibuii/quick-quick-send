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

  get linkState(): LinkState {
    return this.state;
  }

  /** The host's pair key once approved. */
  hostPairKey(): CryptoKey | undefined {
    return this.state === 'approved' ? (this.pairKey ?? undefined) : undefined;
  }

  /** After the first ROOM_JOINED (not after a reconnect: the keys are kept). */
  async start(ownPeerId: number): Promise<void> {
    const { roomCode, inviteId, mode, password } = this.deps;
    this.pairing = new MemberPairing({ roomCode, peerId: ownPeerId, inviteId }, mode, password);
    await this.deps.send(HOST_PEER_ID, this.pairing.start());
  }

  async onPakeMsg(from: number, raw: Bytes): Promise<void> {
    if (from !== HOST_PEER_ID || this.pairing === null) {
      return;
    }
    const result = await this.pairing.onPakeMsg(raw);
    if (!result.ok) {
      this.fail(result.error);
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
    if (this.state !== 'waiting_approval') {
      return;
    }
    this.state = approved ? 'approved' : 'failed';
    this.deps.emit({ type: approved ? 'approved' : 'rejected' });
  }

  private fail(reason: PairingError) {
    this.pairing = null;
    this.state = 'failed';
    this.deps.emit({ type: 'pairing_failed', reason });
  }
}
