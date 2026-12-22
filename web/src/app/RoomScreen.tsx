import { useEffect, useState } from 'react';

import type { CommandFailure } from '../core/client';
import { HostRoom } from '../features/host/HostRoom';
import { MemberRoom } from '../features/member/MemberRoom';
import { RoomSavePanel } from '../features/receive/SavePanel';
import { useRoomStore } from '../features/room/context';
import { errorText } from '../features/room/errors';
import { LeaveSheet } from '../features/room/LeaveSheet';
import { Notices } from '../features/room/Notices';
import { isReceiving, isSending, receiveProgress } from '../features/room/progress';
import { RoomEnded } from '../features/room/RoomEnded';
import type { RoomEnd, RoomState } from '../features/room/state';
import { t } from '../lib/i18n';
import { Button } from '../ui/controls';
import { Note } from '../ui/layout';
import { useNoPullToRefresh } from './use-no-pull-to-refresh';

export function RoomScreen({ room }: { room: RoomState }) {
  const [leaving, setLeaving] = useState(false);
  const open = room.end === null;
  useStayOnPage(open, () => {
    setLeaving(true);
  });
  useNoPullToRefresh(open && (isSending(room) || isReceiving(room)));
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
  const canReplace = room.role === 'host' && isClosedWhileWaiting(room.end);
  return (
    <main className="screen">
      {room.end !== null && <RoomEnded room={room} end={room.end} summary={summary} />}
      <div className="stack">
        <RoomSavePanel room={room} />
        {canReplace && <NewRoomButton quiet={filesDone > 0} />}
        <Button quiet={filesDone > 0 || canReplace} onClick={() => void store.leave()}>
          {t('common.goHome')}
        </Button>
      </div>
    </main>
  );
}

/** Nobody ended the room on purpose: the host most likely still wants one. */
function isClosedWhileWaiting(end: RoomEnd | null): boolean {
  return end?.kind === 'nobody_came' || end?.kind === 'away';
}

function NewRoomButton({ quiet }: { quiet: boolean }) {
  const store = useRoomStore();
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<CommandFailure | null>(null);
  const create = async () => {
    setBusy(true);
    setFailure(await store.createAnother());
    setBusy(false);
  };
  return (
    <>
      {failure !== null && <Note icon="alert">{t(errorText(failure.code).title)}</Note>}
      <Button icon="plus" quiet={quiet} disabled={busy} onClick={() => void create()}>
        {t('end.newRoom')}
      </Button>
    </>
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
