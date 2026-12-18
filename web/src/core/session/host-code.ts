// The host's pairing secrets: the shared code (PIN and QR secret) and the
// personal invites (ADR-0008). Only in memory: after a reload there is a new
// shared code and old invites are gone (crypto-spec §6).

import type { Bytes } from '../../lib/bytes';
import { generateInviteId, generatePin, generateSecret } from '../crypto';
import type { HostSecrets } from './pairing';

/**
 * PIN pairings the host answers without getting a valid confirmation back. A
 * guesser stays silent after a miss, so every answer counts until confirmed
 * (crypto-spec §3). Not a relay limit: the relay itself may be guessing.
 * Above `max_receivers`, so people pairing at the same moment all fit.
 */
const MAX_UNCONFIRMED_PIN_GUESSES = 10;

export interface Invite {
  /** Given by the host, so it can be trusted more than what a device claims. */
  name: string;
  secret: Bytes;
  /** Approve without asking: whoever pairs with the secret had the link. */
  autoApprove: boolean;
}

export class HostCode implements HostSecrets {
  readonly pin = generatePin();
  readonly roomSecret = generateSecret();
  private readonly invites = new Map<string, Invite>();
  private pinGuesses = 0;

  constructor(public sharedCodeEnabled: boolean) {}

  invite(inviteId: string): Invite | undefined {
    return this.invites.get(inviteId);
  }

  inviteSecret(inviteId: string): Bytes | undefined {
    return this.invites.get(inviteId)?.secret;
  }

  takePinGuess(): boolean {
    if (this.pinGuesses >= MAX_UNCONFIRMED_PIN_GUESSES) {
      return false;
    }
    this.pinGuesses += 1;
    return true;
  }

  returnPinGuess(): void {
    this.pinGuesses -= 1;
  }

  newInvite(name: string, autoApprove: boolean): { inviteId: string; invite: Invite } {
    return {
      inviteId: generateInviteId(),
      invite: { name, secret: generateSecret(), autoApprove },
    };
  }

  addInvite(inviteId: string, invite: Invite): void {
    this.invites.set(inviteId, invite);
  }

  removeInvite(inviteId: string): void {
    this.invites.delete(inviteId);
  }
}
