import { t } from '../../lib/i18n';
import { Button } from '../../ui/controls';
import { unsavedFiles } from '../room/progress';
import type { RoomState } from '../room/state';
import { useSave } from './use-save';

/** Saves what has arrived so far; nothing to show before the first file. */
export function SaveButton({ room }: { room: RoomState }) {
  const { state, save } = useSave();
  const unsaved = unsavedFiles(room);
  const savedCount = [...room.incoming.values()].filter((f) => f.saved).length;
  if (unsaved.length === 0) {
    return savedCount === 0 ? null : (
      <p className="soft center">{t('receive.saved', { count: savedCount })}</p>
    );
  }
  const ids = unsaved.map((f) => f.info.fileId);
  return (
    <div className="stack">
      {state === 'failed' && <p role="alert">{t('receive.saveFailed')}</p>}
      <Button
        icon="save"
        disabled={state === 'saving'}
        onClick={() => void save(room.roomCode, ids)}
      >
        {state === 'saving' ? t('receive.saving') : t('receive.save', { count: ids.length })}
      </Button>
    </div>
  );
}
