import { useEffect } from 'react';

import { t } from '../../lib/i18n';
import { Button, IconButton } from '../../ui/controls';
import { Icon } from '../../ui/Icon';
import { Sheet } from '../../ui/layout';
import { useRoomStore } from '../room/context';
import { filesBeingSent } from '../room/progress';
import type { RoomState } from '../room/state';

interface StopSendingSheetProps {
  room: RoomState;
  onClose: () => void;
}

/** Stops one file or all of them; closes by itself once nothing is left. */
export function StopSendingSheet({ room, onClose }: StopSendingSheetProps) {
  const store = useRoomStore();
  const files = filesBeingSent(room).map((f) => f.info);
  const none = files.length === 0;
  useEffect(() => {
    if (none) {
      onClose();
    }
  }, [none, onClose]);
  return (
    <Sheet label={t('stop.title')} onClose={onClose}>
      <h2>{t('stop.title')}</h2>
      <p className="soft">{t('stop.text')}</p>
      <ul>
        {files.map(({ fileId, name }) => (
          <li key={fileId} className="row">
            <Icon name="file" />
            <span className="grow">{name}</span>
            <IconButton
              icon="close"
              label={t('stop.one', { name })}
              onClick={() => void store.dropFiles([fileId])}
            />
          </li>
        ))}
      </ul>
      <div className="stack">
        <Button onClick={onClose}>{t('stop.keep')}</Button>
        <Button quiet icon="trash" onClick={() => void store.dropFiles(files.map((f) => f.fileId))}>
          {t('stop.all', { count: files.length })}
        </Button>
      </div>
    </Sheet>
  );
}
