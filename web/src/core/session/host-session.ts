// The host's session: pairs and approves members, offers files to them.

import type { ControlBody, Message } from '../protocol';
import type { StoredPeer } from '../storage/sessions';
import { toBase64Url } from '../crypto';
import type { Joined } from './handshake';
import type { HostCode } from './host-code';
import { HostPeers } from './host-peers';
import { RoomSession, type SessionDeps } from './room-session';

export interface HostOptions {
  roomCode: string;
  hostToken: string;
  deviceName: string;
  code: HostCode;
}

export class HostSession extends RoomSession {
  private readonly peers: HostPeers;
  private readonly code: HostCode;

  constructor(deps: SessionDeps, options: HostOptions) {
    const { roomCode, hostToken, deviceName, code } = options;
    super(deps, {
      room_code: roomCode,
      role: 'host',
      device_name: deviceName,
      host_token: hostToken,
    });
    this.code = code;
    this.peers = new HostPeers({
      roomCode,
      secrets: code,
      nameOf: (inviteId) => code.invite(inviteId)?.name,
      send: (to, message) => this.connection.send(to, message),
      emit: (event) => {
        this.emit(event);
      },
    });
    this.peers.restore(deps.saved?.peers ?? new Map<number, StoredPeer>());
  }

  /** The host compared the SAS. */
  async approve(peerId: number, approved: boolean): Promise<void> {
    const inviteId = this.peers.pairedInvite(peerId);
    await this.peers.approve(peerId, approved);
    if (inviteId !== null) {
      if (!approved) {
        // Refused after pairing: whoever used the link knew its secret, so
        // the link has leaked. The host makes a new one for the real person.
        await this.connection.send(0, { type: 'INVITE_UPDATE', body: { remove: [inviteId] } });
      }
      // Approved: the relay has used it up as well.
      this.code.removeInvite(inviteId);
    }
    await this.save();
  }

  async kick(peerId: number, reason?: string): Promise<void> {
    await this.peers.kick(peerId, reason);
    this.onPeerGone(peerId);
    await this.save();
  }

  async lock(locked: boolean): Promise<void> {
    await this.connection.send(0, { type: 'LOCK_ROOM', body: { locked } });
  }

  /** A single-use invite for one person; its secret goes into the link only. */
  async addInvite(name: string, autoApprove: boolean) {
    const { inviteId, invite } = this.code.newInvite(name, autoApprove);
    await this.connection.send(0, { type: 'INVITE_UPDATE', body: { add: [inviteId] } });
    this.code.addInvite(inviteId, invite);
    return { inviteId, secret: toBase64Url(invite.secret) };
  }

  async removeInvite(inviteId: string): Promise<void> {
    this.code.removeInvite(inviteId);
    await this.connection.send(0, { type: 'INVITE_UPDATE', body: { remove: [inviteId] } });
  }

  /** Off: only people with a personal invite can still get in. */
  async enableSharedCode(enabled: boolean): Promise<void> {
    await this.connection.send(0, { type: 'INVITE_UPDATE', body: { shared_code: enabled } });
    this.code.sharedCodeEnabled = enabled;
    await this.save();
  }

  /** Offers files to `targets`, by default every approved member online. */
  sendFiles(files: readonly File[], targets = this.peers.approvedPeers()): Promise<void> {
    return this.offer(files, targets);
  }

  /** Without this the relay keeps the room for a host that merely lost its connection. */
  protected goodbye(): Message {
    return { type: 'CLOSE_ROOM', body: {} };
  }

  protected pairKeyOf(peerId: number): CryptoKey | undefined {
    return this.peers.pairKeyOf(peerId);
  }

  protected storedPeers(): Map<number, StoredPeer> {
    return this.peers.stored();
  }

  protected override storedSettings() {
    return { shared_code: this.code.sharedCodeEnabled };
  }

  protected onSeated(): Promise<void> {
    return Promise.resolve();
  }

  protected async onFilesOpen({ members }: Joined): Promise<void> {
    for (const peerId of members === undefined ? [] : this.peers.missing(members)) {
      await this.onPeerLeft({ peer_id: peerId, reason: 'left', grace_seconds: 0 });
    }
  }

  protected async onRoleMessage(from: number, message: Message): Promise<void> {
    if (message.type === 'PEER_JOINED') {
      await this.peers.onPeerJoined(message.body);
      await this.onPeerBack(message.body.peer_id);
    } else if (message.type === 'PEER_LEFT') {
      await this.onPeerLeft(message.body);
    } else if (message.type === 'PAKE_MSG') {
      await this.peers.onPakeMsg(from, message.body.raw);
    } else if (message.type === 'KEY_CONFIRM') {
      await this.peers.onKeyConfirm(from, message.body.mac);
      await this.autoApprove(from);
    }
  }

  private async onPeerLeft(body: ControlBody<'PEER_LEFT'>): Promise<void> {
    this.peers.onPeerLeft(body);
    if (body.grace_seconds === 0) {
      this.onPeerGone(body.peer_id);
      await this.save();
    }
  }

  private async autoApprove(peerId: number): Promise<void> {
    const inviteId = this.peers.pairedInvite(peerId);
    if (inviteId !== null && this.code.invite(inviteId)?.autoApprove === true) {
      await this.approve(peerId, true);
    }
  }
}
