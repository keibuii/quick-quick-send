import { useState } from 'react';

import type { SavedRoom } from '../../core/client';
import { isInAppBrowser } from '../../lib/device';
import { t } from '../../lib/i18n';
import { cleanDeviceName, DEVICE_NAME_MAX } from '../../lib/device-name';
import { Button, TextField } from '../../ui/controls';
import { Message } from '../../ui/layout';
import { useRoomStore } from '../room/context';
import { roomUrl, type RoomTarget } from '../room/invite-url';
import { useCopy } from '../room/use-copy';
import { useSettings } from '../settings/context';
import './join.css';

interface ConfirmScreenProps {
  target: RoomTarget;
  onJoin: () => void;
  onCancel: () => void;
}

/** Last step before joining: one tap, with the name ready to change. */
export function ConfirmScreen({ target, onJoin, onCancel }: ConfirmScreenProps) {
  const { store, settings, defaultName } = useSettings();
  const [name, setName] = useState(settings.deviceName || defaultName);
  const [stayHere, setStayHere] = useState(!isInAppBrowser(navigator));
  if (!stayHere) {
    return (
      <InAppBrowserScreen
        target={target}
        onStay={() => {
          setStayHere(true);
        }}
      />
    );
  }
  // The host already named the person behind a personal invite.
  const invited = target.credential.kind === 'invite';
  const submit = () => {
    const chosen = cleanDeviceName(name);
    if (!invited) {
      store.update({ deviceName: chosen === defaultName ? '' : chosen });
    }
    onJoin();
  };
  return (
    <main className="screen">
      <form
        className="form"
        onSubmit={(event) => {
          event.preventDefault();
          submit();
        }}
      >
        <Message
          icon={invited ? 'invite' : 'link'}
          title={t('join.room', { code: target.roomCode })}
        >
          {invited && t('join.inviteHint')}
        </Message>
        {!invited && (
          <TextField
            icon="phone"
            label={t('settings.deviceName')}
            value={name}
            placeholder={defaultName}
            maxLength={DEVICE_NAME_MAX}
            onChange={setName}
          />
        )}
        <div className="stack">
          <Button submit icon="check">
            {t('join.enter')}
          </Button>
          <Button quiet onClick={onCancel}>
            {t('common.goHome')}
          </Button>
        </div>
      </form>
    </main>
  );
}

function InAppBrowserScreen({ target, onStay }: { target: RoomTarget; onStay: () => void }) {
  const { copied, copy } = useCopy();
  return (
    <main className="screen">
      <Message warning icon="alert" title={t('browser.title')}>
        {t('browser.text')}
      </Message>
      <div className="stack">
        <Button
          icon={copied ? 'check' : 'link'}
          onClick={() => {
            copy(roomUrl(location.origin, target));
          }}
        >
          {t(copied ? 'browser.copied' : 'browser.copy')}
        </Button>
        <Button quiet onClick={onStay}>
          {t('browser.stay')}
        </Button>
      </div>
    </main>
  );
}

interface SwitchRoomScreenProps {
  current: SavedRoom;
  next: RoomTarget;
  onStay: () => void;
  onSwitched: () => void;
}

/** Opened a link while still in another room. */
export function SwitchRoomScreen({ current, next, onStay, onSwitched }: SwitchRoomScreenProps) {
  const store = useRoomStore();
  const [leaving, setLeaving] = useState(false);
  const codes = { code: current.roomCode, next: next.roomCode };
  const leave = async () => {
    setLeaving(true);
    await store.forget(current.roomCode);
    onSwitched();
  };
  return (
    <main className="screen">
      <Message icon="alert" title={t('saved.leaveFirst', codes)}>
        {t(current.role === 'host' ? 'saved.leaveFirstHost' : 'saved.leaveFirstMember', codes)}
      </Message>
      <div className="stack">
        <Button disabled={leaving} onClick={onStay}>
          {t('saved.stay', codes)}
        </Button>
        <Button quiet icon="leave" disabled={leaving} onClick={() => void leave()}>
          {t('saved.switch', codes)}
        </Button>
      </div>
    </main>
  );
}
