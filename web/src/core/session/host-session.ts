// The host's session: pairs and approves members, offers files to them.

import type { Message } from '../protocol';
import type { StoredPeer } from '../storage/sessions';
import { HostPeers } from './host-peers';
import type { HostSecrets } from './pairing';
import { RoomSession, type SessionDeps } from './room-session';

export interface HostOptions {
  roomCode: string;
  hostToken: string;
  deviceName: string;
  secrets: HostSecrets;
}

export class HostSession extends RoomSession {
  private readonly peers: HostPeers;

  constructor(deps: SessionDeps, options: HostOptions) {
    const { roomCode, hostToken, deviceName, secrets } = options;
    super(deps, {
      room_code: roomCode,
      role: 'host',
      device_name: deviceName,
      host_token: hostToken,
    });
    this.peers = new HostPeers({
      roomCode,
      secrets,
      send: (to, message) => this.connection.send(to, message),
      emit: (event) => {
        this.emit(event);
      },
    });
    this.peers.restore(deps.saved?.peers ?? new Map<number, StoredPeer>());
  }

  /** The host compared the SAS. */
  async approve(peerId: number, approved: boolean): Promise<void> {
    await this.peers.approve(peerId, approved);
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

  /** Offers files to `targets`, by default every approved member online. */
  sendFiles(files: readonly File[], targets = this.peers.approvedPeers()): Promise<void> {
    return this.offer(files, targets);
  }

  protected pairKeyOf(peerId: number): CryptoKey | undefined {
    return this.peers.pairKeyOf(peerId);
  }

  protected storedPeers(): Map<number, StoredPeer> {
    return this.peers.stored();
  }

  protected onSeated(): Promise<void> {
    return Promise.resolve();
  }

  protected async onRoleMessage(from: number, message: Message): Promise<void> {
    if (message.type === 'PEER_JOINED') {
      await this.peers.onPeerJoined(message.body);
      await this.onPeerBack(message.body.peer_id);
    } else if (message.type === 'PEER_LEFT') {
      this.peers.onPeerLeft(message.body);
      if (message.body.grace_seconds === 0) {
        this.onPeerGone(message.body.peer_id);
        await this.save();
      }
    } else if (message.type === 'PAKE_MSG') {
      await this.peers.onPakeMsg(from, message.body.raw);
    } else if (message.type === 'KEY_CONFIRM') {
      await this.peers.onKeyConfirm(from, message.body.mac);
    }
  }
}
