// A member's session: pairs with the host, waits for approval, and may send
// files back to the host.

import type { Bytes } from '../../lib/bytes';
import type { PakeMode } from '../crypto';
import type { Message } from '../protocol';
import type { StoredPeer } from '../storage/sessions';
import { HOST_PEER_ID, MemberLink } from './member-link';
import { RoomSession, type SessionDeps } from './room-session';

export interface MemberOptions {
  roomCode: string;
  deviceName: string;
  inviteId: string | null;
  mode: PakeMode;
  /** PIN (ASCII) or the secret from the link fragment; unused once approved. */
  password: Bytes;
}

const HOST_NAME = 'host';

export class MemberSession extends RoomSession {
  private readonly link: MemberLink;
  private ownPeerId = 0;

  constructor(deps: SessionDeps, options: MemberOptions) {
    const { roomCode, deviceName, inviteId, mode, password } = options;
    super(deps, {
      room_code: roomCode,
      role: 'member',
      device_name: deviceName,
      ...(inviteId === null ? {} : { invite_id: inviteId }),
    });
    this.link = new MemberLink({
      roomCode,
      inviteId,
      mode,
      password,
      send: (to, message) => this.connection.send(to, message),
      emit: (event) => {
        this.emit(event);
      },
    });
    const host = deps.saved?.peers.get(HOST_PEER_ID);
    if (host !== undefined) {
      this.link.restore(host.pair_key);
    }
  }

  sendFiles(files: readonly File[]): Promise<void> {
    return this.offer(files, this.link.hostPairKey() === undefined ? [] : [HOST_PEER_ID]);
  }

  protected pairKeyOf(peerId: number): CryptoKey | undefined {
    return peerId === HOST_PEER_ID ? this.link.hostPairKey() : undefined;
  }

  protected storedPeers(): Map<number, StoredPeer> {
    const pairKey = this.link.hostPairKey();
    return new Map(
      pairKey === undefined ? [] : [[HOST_PEER_ID, { pair_key: pairKey, device_name: HOST_NAME }]],
    );
  }

  protected goodbye(): Message {
    return { type: 'LEAVE_ROOM', body: {} };
  }

  protected onSeated(peerId: number): Promise<void> {
    this.ownPeerId = peerId;
    return this.link.start(peerId);
  }

  protected onFilesOpen(): Promise<void> {
    return Promise.resolve();
  }

  protected async onRoleMessage(from: number, message: Message): Promise<void> {
    if (message.type === 'PAKE_MSG') {
      await this.link.onPakeMsg(from, message.body.raw);
    } else if (message.type === 'KEY_CONFIRM') {
      await this.link.onKeyConfirm(from, message.body.mac);
    } else if (message.type === 'PEER_APPROVE' && from === HOST_PEER_ID) {
      this.link.onApprove(message.body.approved);
      if (message.body.approved) {
        await this.save();
      } else {
        this.end();
      }
    } else if (message.type === 'PEER_LEFT' && message.body.peer_id === HOST_PEER_ID) {
      this.emit({ type: 'host_away', graceSeconds: message.body.grace_seconds });
    } else if (message.type === 'PEER_JOINED' && message.body.peer_id === HOST_PEER_ID) {
      this.emit({ type: 'host_back' });
      await this.link.onHostBack(this.ownPeerId);
    } else if (message.type === 'KICK' && from === HOST_PEER_ID) {
      const { reason } = message.body;
      this.emit(reason === undefined ? { type: 'kicked' } : { type: 'kicked', reason });
      this.end();
    }
  }
}
