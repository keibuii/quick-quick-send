import { useState } from 'react';

import type { CommandFailure } from '../../core/client';
import { t } from '../../lib/i18n';
import { cleanDeviceName, DEVICE_NAME_MAX } from '../../lib/device-name';
import { Button, IconButton, SwitchRow, TextField } from '../../ui/controls';
import { Icon } from '../../ui/Icon';
import { Header, Sheet } from '../../ui/layout';
import { useRoomStore } from '../room/context';
import { errorText } from '../room/errors';
import { roomUrl } from '../room/invite-url';
import { canShareLinks, shareLink } from '../room/share-link';
import type { Invite, RoomState } from '../room/state';
import { useCopy } from '../room/use-copy';

interface InviteSheetProps {
  room: RoomState;
  onClose: () => void;
}

/** A link for one person, good for one use. */
export function InviteSheet({ room, onClose }: InviteSheetProps) {
  const store = useRoomStore();
  const { copied, copy } = useCopy();
  const [name, setName] = useState('');
  const [autoApprove, setAutoApprove] = useState(false);
  const [failure, setFailure] = useState<CommandFailure | null>(null);
  const linkOf = ({ inviteId, secret }: Invite) => {
    const credential = { kind: 'invite' as const, inviteId, secret };
    return roomUrl(location.origin, { roomCode: room.roomCode, credential });
  };
  const send = async () => {
    const invite = await store.invite(cleanDeviceName(name), autoApprove);
    setFailure(invite.ok ? null : invite.error);
    if (invite.ok) {
      setName('');
      const link = linkOf(invite.value);
      if (!canShareLinks() || !(await shareLink(link))) {
        copy(link);
      }
    }
  };
  return (
    <Sheet label={t('invite.title')} onClose={onClose}>
      <Header title={t('invite.title')}>
        <IconButton icon="close" label={t('common.close')} onClick={onClose} />
      </Header>
      <form
        className="form"
        onSubmit={(event) => {
          event.preventDefault();
          void send();
        }}
      >
        <TextField
          icon="user"
          label={t('invite.name')}
          value={name}
          maxLength={DEVICE_NAME_MAX}
          onChange={setName}
        />
        <div>
          <SwitchRow
            icon="check"
            label={t('invite.autoApprove')}
            checked={autoApprove}
            onChange={setAutoApprove}
          />
          <p className="soft small">{t('invite.autoApproveHint')}</p>
        </div>
        {failure !== null && <p role="alert">{t(errorText(failure.code).title)}</p>}
        <Button submit icon={copied ? 'check' : 'share'} disabled={name.trim() === ''}>
          {t(copied ? 'browser.copied' : 'invite.send')}
        </Button>
      </form>
      <UnusedInvites
        invites={room.invites}
        onCopy={(invite) => {
          copy(linkOf(invite));
        }}
      />
    </Sheet>
  );
}

interface UnusedInvitesProps {
  invites: readonly Invite[];
  onCopy: (invite: Invite) => void;
}

function UnusedInvites({ invites, onCopy }: UnusedInvitesProps) {
  const store = useRoomStore();
  if (invites.length === 0) {
    return null;
  }
  return (
    <section>
      <h3>{t('invite.unused')}</h3>
      <ul>
        {invites.map((invite) => (
          <li key={invite.inviteId} className="row">
            <Icon name="user" />
            <span className="grow">{invite.name}</span>
            <IconButton
              icon="link"
              label={t('invite.copyFor', { name: invite.name })}
              onClick={() => {
                onCopy(invite);
              }}
            />
            <IconButton
              icon="close"
              label={t('invite.revoke', { name: invite.name })}
              onClick={() => void store.revokeInvite(invite.inviteId)}
            />
          </li>
        ))}
      </ul>
    </section>
  );
}
