import { useCallback, useState } from 'react';

import { formatBytes } from '../../lib/format-bytes';
import { formatClock } from '../../lib/format-time';
import { t } from '../../lib/i18n';
import { Button, IconButton } from '../../ui/controls';
import { Icon } from '../../ui/Icon';
import { Fact, Header, Message, Note, Ring, Spacer } from '../../ui/layout';
import { OfferPicker } from '../receive/OfferPicker';
import { ReceivedTiles } from '../receive/ReceivedTiles';
import { RoomSavePanel } from '../receive/SavePanel';
import { KeepOpenNote } from '../room/KeepOpenNote';
import { LeaveSheet } from '../room/LeaveSheet';
import {
  filesWithoutSource,
  isReceiving,
  isSending,
  offeredFiles,
  percent,
  receiveProgress,
  sendProgress,
} from '../room/progress';
import type { RoomState } from '../room/state';
import { TransferLine } from '../room/TransferLine';
import { useSecondsLeft } from '../room/use-now';
import { useTimeLeft } from '../room/use-time-left';
import { PickScreen } from '../send/PickScreen';
import { ReselectScreen } from '../send/ReselectScreen';
import { StopSendingSheet } from '../send/StopSendingSheet';
import { useFilePicker } from '../send/use-file-picker';
import { useSettings } from '../settings/context';
import './member.css';

export function MemberRoom({ room }: { room: RoomState }) {
  const [leaving, setLeaving] = useState(false);
  const [picked, setPicked] = useState<File[] | null>(null);
  const { pick, chooser } = useFilePicker(setPicked);
  const offers = offeredFiles(room);
  const closePicker = () => {
    setPicked(null);
  };
  if (picked !== null) {
    return (
      <PickScreen canSend room={room} initial={picked} onClose={closePicker} onSent={closePicker} />
    );
  }
  if (filesWithoutSource(room).length > 0) {
    return <ReselectScreen room={room} />;
  }
  const title =
    offers.length > 0
      ? t('offer.fromHost', { count: offers.length })
      : t('room.title', { code: room.roomCode });
  return (
    <main className="screen">
      <Header title={title}>
        <IconButton
          icon="leave"
          label={t('room.leave')}
          onClick={() => {
            setLeaving(true);
          }}
        />
      </Header>
      <MemberNotes room={room} />
      <MemberBody room={room} onSend={pick} />
      {chooser}
      {leaving && (
        <LeaveSheet
          room={room}
          onClose={() => {
            setLeaving(false);
          }}
        />
      )}
    </main>
  );
}

function MemberNotes({ room }: { room: RoomState }) {
  const { settings } = useSettings();
  const secondsLeft = useSecondsLeft(room.hostAwayUntil);
  if (!room.connected && room.joined) {
    return <Note icon="offline">{t('room.reconnecting')}</Note>;
  }
  return (
    <>
      {secondsLeft !== null && (
        <Note icon="timer">
          <b>{t('member.hostAway')}</b>
          <br />
          {t('member.hostAwayText', { time: formatClock(secondsLeft) })}
        </Note>
      )}
      {(isReceiving(room) || isSending(room)) && (
        <KeepOpenNote
          activity={isReceiving(room) ? 'receiving' : 'sending'}
          keepAwake={settings.keepAwake}
        />
      )}
    </>
  );
}

function MemberBody({ room, onSend }: { room: RoomState; onSend: () => void }) {
  const offers = offeredFiles(room);
  // After a reload the approval is known before the connection is back.
  if (room.approval !== 'approved' || !room.joined) {
    return <Joining room={room} />;
  }
  if (offers.length > 0) {
    return <OfferPicker offers={offers} />;
  }
  const received = receiveProgress(room);
  return (
    <>
      {received.files === 0 ? (
        <Message icon="check" title={t('member.joined')}>
          {t('member.joinedHint')}
        </Message>
      ) : (
        <>
          <Receiving room={room} />
          <Spacer />
        </>
      )}
      <SentBack room={room} />
      <div className="stack">
        <RoomSavePanel room={room} />
        <Button quiet icon="up" onClick={onSend}>
          {t('send.toHost')}
        </Button>
      </div>
    </>
  );
}

function Joining({ room }: { room: RoomState }) {
  if (room.approval !== 'waiting') {
    return <Message icon="clock" title={t('join.connecting')} />;
  }
  return (
    <>
      <Spacer />
      <div className="sas-large" aria-label={room.sas.join(' ')}>
        {room.sas.map((picture) => (
          <span key={picture}>{picture}</span>
        ))}
      </div>
      <h2 className="center">{t('member.compare')}</h2>
      <p className="soft center">{t('member.compareHint')}</p>
      <Spacer />
      <p className="center">
        <Icon name="clock" /> {t('member.waiting')}
      </p>
    </>
  );
}

function Receiving({ room }: { room: RoomState }) {
  const progress = receiveProgress(room);
  const timeLeft = useTimeLeft(progress);
  const done = progress.files === progress.filesDone;
  return (
    <>
      <Ring className="own-progress" percent={percent(progress)}>
        <Icon name={done ? 'check' : 'down'} label={t('room.received')} />
        <strong>{percent(progress)}%</strong>
        <Fact icon="file" label={t('room.fileCount')}>
          {progress.filesDone}/{progress.files}
        </Fact>
      </Ring>
      <div className="facts soft">
        <Fact icon="disk" label={t('room.size')}>
          {formatBytes(progress.bytesDone)} / {formatBytes(progress.bytes)}
        </Fact>
        {timeLeft !== null && (
          <Fact icon="clock" label={t('room.timeLeft')}>
            {timeLeft}
          </Fact>
        )}
      </div>
      <ReceivedTiles room={room} />
    </>
  );
}

function SentBack({ room }: { room: RoomState }) {
  const [stopping, setStopping] = useState(false);
  const close = useCallback(() => {
    setStopping(false);
  }, []);
  const progress = sendProgress(room);
  if (progress.files === 0) {
    return null;
  }
  const done = progress.files === progress.filesDone;
  return (
    <>
      <TransferLine
        label={t(done ? 'send.toHostDone' : 'send.toHostProgress')}
        progress={progress}
        onStop={
          isSending(room)
            ? () => {
                setStopping(true);
              }
            : undefined
        }
      />
      {stopping && <StopSendingSheet room={room} onClose={close} />}
    </>
  );
}
