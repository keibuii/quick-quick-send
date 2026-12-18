// The host's view of the members: pairing, approval, kick, lock
// (docs/design/02-room-model.md, member lifecycle).

import type { Bytes } from '../../lib/bytes';
import type { ControlBody, Message } from '../protocol';
import type { StoredPeer } from '../storage/sessions';
import type { RoomEvent } from './events';
import { HostPairing, type HostSecrets, type PairingError } from './pairing';

interface Member {
  deviceName: string;
  inviteId: string | null;
  /** While the PAKE exchange runs; `null` once it succeeded. */
  pairing: HostPairing | null;
  pairKey: CryptoKey | null;
  /** The host compared the SAS and said yes; survives a reconnect. */
  approved: boolean;
  connected: boolean;
}

export interface HostPeersDeps {
  roomCode: string;
  secrets: HostSecrets;
  /** The name the host gave an invite; shown instead of what the device claims. */
  nameOf?(inviteId: string): string | undefined;
  send(peerId: number, message: Message): Promise<void>;
  emit(event: RoomEvent): void;
}

export class HostPeers {
  private readonly members = new Map<number, Member>();

  constructor(private readonly deps: HostPeersDeps) {}

  /** Members approved before a reload: their keys are known, no pairing needed. */
  restore(peers: ReadonlyMap<number, StoredPeer>): void {
    for (const [peerId, { pair_key: pairKey, device_name: deviceName }] of peers) {
      const seat = { deviceName, inviteId: null, pairing: null, connected: true };
      this.members.set(peerId, { ...seat, pairKey, approved: true });
      this.deps.emit({ type: 'peer_joined', peerId, deviceName, inviteId: null });
      this.deps.emit({ type: 'peer_approved', peerId });
    }
  }

  /** Pair key of an approved member, for MANIFEST and KEY_WRAP. */
  pairKeyOf(peerId: number): CryptoKey | undefined {
    const member = this.members.get(peerId);
    return member?.approved === true ? (member.pairKey ?? undefined) : undefined;
  }

  /** The invite of a member that paired and waits for approval. */
  pairedInvite(peerId: number): string | null {
    const member = this.members.get(peerId);
    return member?.pairKey && !member.approved ? member.inviteId : null;
  }

  /** Approved members that are online. */
  approvedPeers(): number[] {
    return [...this.members].filter(([, m]) => m.approved && m.connected).map(([id]) => id);
  }

  /** What to keep for a reload: approved members only. */
  stored(): Map<number, StoredPeer> {
    const peers = new Map<number, StoredPeer>();
    for (const [peerId, { approved, pairKey, deviceName }] of this.members) {
      if (approved && pairKey !== null) {
        peers.set(peerId, { pair_key: pairKey, device_name: deviceName });
      }
    }
    return peers;
  }

  async onPeerJoined(body: ControlBody<'PEER_JOINED'>): Promise<void> {
    const { peer_id: peerId, device_name, invite_id, reconnect } = body;
    const known = this.members.get(peerId);
    if (reconnect && known?.approved === true) {
      // Same seat, same keys: no new pairing. PEER_APPROVE may have been lost
      // with the old connection, so it is sent again.
      known.connected = true;
      this.deps.emit({ type: 'peer_reconnected', peerId });
      await this.deps.send(peerId, { type: 'PEER_APPROVE', body: { approved: true } });
      return;
    }
    // Not approved yet: both ends pair from the start, whatever was lost.
    const inviteId = invite_id ?? null;
    const invited = inviteId === null ? undefined : this.deps.nameOf?.(inviteId);
    const deviceName = invited ?? device_name;
    const pairing = new HostPairing(
      { roomCode: this.deps.roomCode, peerId, inviteId },
      this.deps.secrets,
    );
    const seat = { deviceName, inviteId, approved: false, connected: true };
    this.members.set(peerId, { ...seat, pairing, pairKey: null });
    this.deps.emit({ type: 'peer_joined', peerId, deviceName, inviteId });
  }

  /** After a join: known members without a seat left while the host was away. */
  missing(seated: readonly number[]): number[] {
    return [...this.members.keys()].filter((peerId) => !seated.includes(peerId));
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
    if (!member?.pairKey || member.approved) {
      return;
    }
    await this.deps.send(peerId, { type: 'PEER_APPROVE', body: { approved } });
    if (approved) {
      member.approved = true;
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
      member.connected = false;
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
