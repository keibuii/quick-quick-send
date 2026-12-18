import { t } from '../../lib/i18n';
import { Button, IconButton, LinkRow, SwitchRow } from '../../ui/controls';
import { Header, Sheet } from '../../ui/layout';
import { useRoomStore } from '../room/context';
import type { RoomState } from '../room/state';

interface RoomSettingsSheetProps {
  room: RoomState;
  onClose: () => void;
  onInvite: () => void;
  onLeave: () => void;
}

export function RoomSettingsSheet({ room, onClose, onInvite, onLeave }: RoomSettingsSheetProps) {
  const store = useRoomStore();
  return (
    <Sheet label={t('room.settings')} onClose={onClose}>
      <Header title={t('room.title', { code: room.roomCode })}>
        <IconButton icon="close" label={t('common.close')} onClick={onClose} />
      </Header>
      <div>
        <SwitchRow
          icon="lock"
          label={t('roomSettings.lock')}
          checked={room.locked}
          onChange={(locked) => void store.lock(locked)}
        />
        <SwitchRow
          icon="qr"
          label={t('roomSettings.sharedCode')}
          checked={room.code?.enabled === true}
          onChange={(enabled) => void store.enableSharedCode(enabled)}
        />
        <LinkRow icon="invite" label={t('roomSettings.invite')} onClick={onInvite} />
      </div>
      <p className="soft small center">{t('roomSettings.closeHint')}</p>
      <div className="actions">
        <Button quiet icon="leave" onClick={onLeave}>
          {t('roomSettings.close')}
        </Button>
      </div>
    </Sheet>
  );
}
