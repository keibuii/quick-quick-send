// The host's view of the members: pairing, approval, kick, lock
// (docs/design/02-room-model.md, member lifecycle).

import type { Bytes } from '../../lib/bytes';
import type { ControlBody, Message } from '../protocol';
import type { RoomEvent } from './events';
import { HostPairing, type HostSecrets, type PairingError } from './pairing';

type MemberState = 'pairing' | 'paired' | 'approved' | 'disconnected';

interface Member {
  deviceName: string;
  inviteId: string | null;
  state: MemberState;
  pairing: HostPairing | null;
  pairKey: CryptoKey | null;
}

export interface HostPeersDeps {
  roomCode: string;
  secrets: HostSecrets;
  send(peerId: number, message: Message): Promise<void>;
  emit(event: RoomEvent): void;
}

export class HostPeers {
  private readonly members = new Map<number, Member>();

  constructor(private readonly deps: HostPeersDeps) {}

  /** Pair key of an approved member, for MANIFEST and KEY_WRAP. */
  pairKeyOf(peerId: number): CryptoKey | undefined {
    const member = this.members.get(peerId);
    return member?.state === 'approved' ? (member.pairKey ?? undefined) : undefined;
  }

  approvedPeers(): number[] {
    return [...this.members].filter(([, m]) => m.state === 'approved').map(([id]) => id);
  }

  onPeerJoined(body: ControlBody<'PEER_JOINED'>): void {
    const { peer_id: peerId, device_name: deviceName, invite_id, reconnect } = body;
    const known = this.members.get(peerId);
    if (reconnect && known !== undefined && known.state !== 'pairing') {
      // Same seat, same keys: no new pairing after a reconnect.
      known.state =
        known.pairKey !== null && known.state === 'disconnected' ? 'approved' : known.state;
      this.deps.emit({ type: 'peer_reconnected', peerId });
      return;
    }
    const inviteId = invite_id ?? null;
    const pairing = new HostPairing(
      { roomCode: this.deps.roomCode, peerId, inviteId },
      this.deps.secrets,
    );
    this.members.set(peerId, { deviceName, inviteId, state: 'pairing', pairing, pairKey: null });
    this.deps.emit({ type: 'peer_joined', peerId, deviceName, inviteId });
  }

  async onPakeMsg(from: number, payload: Bytes): Promise<void> {
    const pairing = this.members.get(from)?.pairing ?? null;
    if (pairing === null) {
      return;
    }
    const replies = await pairing.onPakeMsg(payload);
    if (!replies.ok) {
      await this.failPairing(from, replies.error);
      return;
    }
    for (const reply of replies.value) {
      await this.deps.send(from, reply);
    }
  }

  async onKeyConfirm(from: number, mac: Bytes): Promise<void> {
    const member = this.members.get(from);
    const pairing = member?.pairing ?? null;
    if (member === undefined || pairing === null) {
      return;
    }
    const paired = await pairing.onKeyConfirm(mac);
    if (!paired.ok) {
      await this.failPairing(from, paired.error, member.inviteId);
      return;
    }
    member.pairing = null;
    member.pairKey = paired.value.pairKey;
    member.state = 'paired';
    const { deviceName, inviteId } = member;
    this.deps.emit({
      type: 'peer_paired',
      peerId: from,
      deviceName,
      inviteId,
      sas: paired.value.sas,
    });
  }

  /** The host compared the SAS and decided. A refusal counts as a failed pairing at the relay. */
  async approve(peerId: number, approved: boolean): Promise<void> {
    const member = this.members.get(peerId);
    if (member?.state !== 'paired') {
      return;
    }
    await this.deps.send(peerId, { type: 'PEER_APPROVE', body: { approved } });
    if (approved) {
      member.state = 'approved';
      this.deps.emit({ type: 'peer_approved', peerId });
    } else {
      this.members.delete(peerId);
    }
  }

  async kick(peerId: number, reason?: string): Promise<void> {
    const body = reason === undefined ? { peer_id: peerId } : { peer_id: peerId, reason };
    await this.deps.send(peerId, { type: 'KICK', body });
    this.members.delete(peerId);
  }

  onPeerLeft(body: ControlBody<'PEER_LEFT'>): void {
    const { peer_id: peerId, reason, grace_seconds: graceSeconds } = body;
    const member = this.members.get(peerId);
    if (member !== undefined && graceSeconds > 0) {
      member.state = 'disconnected';
    } else {
      this.members.delete(peerId);
    }
    this.deps.emit({ type: 'peer_left', peerId, reason, graceSeconds });
  }

  /**
   * Wrong PIN or a stranger: send the member away (the relay counts it and
   * locks the room past `max_pake_failures`). A failed invite is revoked:
   * its secret may have leaked (crypto-spec §3).
   */
  private async failPairing(peerId: number, reason: PairingError, inviteId?: string | null) {
    this.deps.emit({ type: 'peer_pairing_failed', peerId, reason });
    await this.kick(peerId, 'pairing_failed');
    if (inviteId !== undefined && inviteId !== null && reason === 'confirm_failed') {
      await this.deps.send(0, { type: 'INVITE_UPDATE', body: { remove: [inviteId] } });
    }
  }
}
