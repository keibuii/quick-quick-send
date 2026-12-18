import { t } from '../../lib/i18n';
import { Button } from '../../ui/controls';
import { Sheet } from '../../ui/layout';
import { useRoomStore } from './context';
import { isSending } from './progress';
import type { RoomState } from './state';

interface LeaveSheetProps {
  room: RoomState;
  onClose: () => void;
}

/** For the host, leaving closes the room for everyone. */
export function LeaveSheet({ room, onClose }: LeaveSheetProps) {
  const store = useRoomStore();
  const host = room.role === 'host';
  const busy = isSending(room) ? t('leave.hostBusy') : t('leave.hostTitle');
  const title = host ? busy : t('leave.memberTitle');
  return (
    <Sheet label={title} onClose={onClose}>
      <h2>{title}</h2>
      <p className="soft">{t(host ? 'leave.hostText' : 'leave.memberText')}</p>
      <div className="stack">
        <Button onClick={onClose}>{t('leave.stay')}</Button>
        <Button quiet icon="leave" onClick={() => void store.leave()}>
          {t(host ? 'leave.hostYes' : 'room.leave')}
        </Button>
      </div>
    </Sheet>
  );
}
