import { wholeMinutes } from '../../lib/format-time';
import { t } from '../../lib/i18n';
import { Button } from '../../ui/controls';
import { Note } from '../../ui/layout';
import type { EndedRoom } from '../room/store';

interface ClosedRoomNoteProps {
  room: EndedRoom;
  onViewFiles: () => void;
}

/** The room could not wait for this device: says why, and where its files are. */
export function ClosedRoomNote({ room, onViewFiles }: ClosedRoomNoteProps) {
  const { files } = room;
  const title = titleOf(room);
  const reason = reasonOf(room);
  return (
    <>
      <Note icon="timer">
        {reason === null ? (
          <b>{title}.</b>
        ) : (
          <>
            <b>{title}</b> {reason}
          </>
        )}
        {files > 0 && ` ${t('closed.filesKept', { count: files })}`}
      </Note>
      {files > 0 && (
        <div className="actions">
          <Button quiet icon="save" onClick={onViewFiles}>
            {t('closed.viewFiles', { count: files })}
          </Button>
        </div>
      )}
    </>
  );
}

/** Without its host a room closes, so only a member can lose its seat in an open one. */
function keepsGoing({ role, seat }: EndedRoom): boolean {
  return role === 'member' && seat === 'lost';
}

function titleOf(room: EndedRoom): string {
  const code = room.roomCode;
  return keepsGoing(room) ? t('closed.seatLost', { code }) : t('end.roomClosed', { code });
}

/**
 * A member cannot know why the room closed. The host was away too long, unless
 * the relay restarted: it keeps rooms in memory only.
 */
function reasonOf(room: EndedRoom): string | null {
  const { role, limits } = room;
  if (limits === null) {
    return null;
  }
  const count = wholeMinutes(limits.disconnect_grace_seconds);
  if (role === 'host') {
    return t('closed.hostWasAway', { count });
  }
  return keepsGoing(room) ? t('closed.wasAway', { count }) : null;
}
