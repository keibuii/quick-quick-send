import { useEffect, useState } from 'react';

import { HostRoom } from '../features/host/HostRoom';
import { MemberRoom } from '../features/member/MemberRoom';
import { RoomSavePanel } from '../features/receive/SavePanel';
import { useRoomStore } from '../features/room/context';
import { LeaveSheet } from '../features/room/LeaveSheet';
import { Notices } from '../features/room/Notices';
import { receiveProgress } from '../features/room/progress';
import { RoomEnded } from '../features/room/RoomEnded';
import type { RoomState } from '../features/room/state';
import { t } from '../lib/i18n';
import { Button } from '../ui/controls';

export function RoomScreen({ room }: { room: RoomState }) {
  const [leaving, setLeaving] = useState(false);
  const open = room.end === null;
  useStayOnPage(open, () => {
    setLeaving(true);
  });
  if (!open) {
    return <EndedScreen room={room} />;
  }
  return (
    <>
      {room.role === 'host' ? <HostRoom room={room} /> : <MemberRoom room={room} />}
      <Notices notices={room.notices} />
      {leaving && (
        <LeaveSheet
          room={room}
          onClose={() => {
            setLeaving(false);
          }}
        />
      )}
    </>
  );
}

function EndedScreen({ room }: { room: RoomState }) {
  const store = useRoomStore();
  const { files, filesDone } = receiveProgress(room);
  const summary = files === 0 ? null : t('end.received', { done: filesDone, total: files });
  return (
    <main className="screen">
      {room.end !== null && <RoomEnded end={room.end} summary={summary} />}
      <div className="stack">
        <RoomSavePanel room={room} />
        <Button quiet={filesDone > 0} onClick={() => void store.leave()}>
          {t('common.goHome')}
        </Button>
      </div>
    </main>
  );
}

/**
 * Leaving by accident would stop the transfer: Back asks first, and closing
 * the tab brings up the browser's own question.
 */
function useStayOnPage(active: boolean, onBack: () => void): void {
  const [ask] = useState(() => onBack);
  useEffect(() => {
    if (!active) {
      return undefined;
    }
    history.pushState(null, '');
    const onPopState = () => {
      history.pushState(null, '');
      ask();
    };
    const onBeforeUnload = (event: BeforeUnloadEvent) => {
      event.preventDefault();
    };
    window.addEventListener('popstate', onPopState);
    window.addEventListener('beforeunload', onBeforeUnload);
    return () => {
      window.removeEventListener('popstate', onPopState);
      window.removeEventListener('beforeunload', onBeforeUnload);
    };
  }, [active, ask]);
}
