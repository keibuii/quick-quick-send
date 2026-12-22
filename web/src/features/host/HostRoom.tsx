import { useCallback, useState } from 'react';

import { formatBytes } from '../../lib/format-bytes';
import { formatTimeOfDay } from '../../lib/format-time';
import { t } from '../../lib/i18n';
import { IconButton } from '../../ui/controls';
import { Icon } from '../../ui/Icon';
import { Header, Note, Spacer } from '../../ui/layout';
import { KeepOpenNote } from '../room/KeepOpenNote';
import { LeaveSheet } from '../room/LeaveSheet';
import { filesWithoutSource, isReceiving, isSending, sendProgress } from '../room/progress';
import type { RoomState } from '../room/state';
import { PickScreen } from '../send/PickScreen';
import { ReselectScreen } from '../send/ReselectScreen';
import { StopSendingSheet } from '../send/StopSendingSheet';
import { useFilePicker } from '../send/use-file-picker';
import { useSettings } from '../settings/context';
import { HostActions } from './HostActions';
import { IncomingFiles } from './IncomingFiles';
import { InviteSheet } from './InviteSheet';
import { KeepOpenSheet } from './KeepOpenSheet';
import { PeerSheet } from './PeerSheet';
import { QrSheet } from './QrSheet';
import { RoomSettingsSheet } from './RoomSettingsSheet';
import { RoundTable } from './RoundTable';

type Open =
  | { kind: 'qr' | 'settings' | 'invite' | 'leave' | 'keepOpen' | 'stop' }
  | { kind: 'peer'; peerId: number }
  | null;

export function HostRoom({ room }: { room: RoomState }) {
  const [open, setOpen] = useState<Open>(null);
  const [picked, setPicked] = useState<File[] | null>(null);
  const [warned, setWarned] = useState(false);
  const close = useCallback(() => {
    setOpen(null);
  }, []);
  const { pick, chooser } = useFilePicker(setPicked);
  if (picked !== null) {
    return (
      <PickScreen
        room={room}
        initial={picked}
        canSend={room.peers.some((p) => p.status === 'approved' && p.online)}
        onClose={() => {
          setPicked(null);
        }}
        onSent={() => {
          setPicked(null);
          setOpen(warned ? null : { kind: 'keepOpen' });
          setWarned(true);
        }}
      />
    );
  }
  if (filesWithoutSource(room).length > 0) {
    return <ReselectScreen room={room} />;
  }
  return (
    <main className="screen">
      <Header title={title(room)}>
        <IconButton
          icon="qr"
          label={t('room.showQr')}
          onClick={() => {
            setOpen({ kind: 'qr' });
          }}
        />
        <IconButton
          icon="tune"
          label={t('room.settings')}
          onClick={() => {
            setOpen({ kind: 'settings' });
          }}
        />
      </Header>
      <HostNotes room={room} />
      <Spacer />
      <RoundTable
        room={room}
        onOpenPeer={(peerId) => {
          setOpen({ kind: 'peer', peerId });
        }}
      />
      <OpenUntil room={room} />
      <Spacer />
      <IncomingFiles room={room} />
      <HostActions
        room={room}
        onPick={pick}
        onShowQr={() => {
          setOpen({ kind: 'qr' });
        }}
        onStop={() => {
          setOpen({ kind: 'stop' });
        }}
      />
      {chooser}
      {open !== null && <OpenSheet room={room} open={open} setOpen={setOpen} onClose={close} />}
    </main>
  );
}

function title(room: RoomState): string {
  const { files, bytes, bytesDone } = sendProgress(room);
  return files === 0
    ? t('room.title', { code: room.roomCode })
    : `${formatBytes(bytesDone)} / ${formatBytes(bytes)}`;
}

/** A room nobody enters does not stay open for ever. */
function OpenUntil({ room: { idleUntil } }: { room: RoomState }) {
  return idleUntil === null ? null : (
    <p className="soft center">
      <span className="fact">
        <Icon name="timer" />
        {t('room.openUntil', { time: formatTimeOfDay(idleUntil) })}
      </span>
    </p>
  );
}

/** What needs attention, most urgent first; the reminder stays as long as files move. */
function HostNotes({ room }: { room: RoomState }) {
  const { settings } = useSettings();
  const sending = isSending(room);
  const away = room.peers.filter((p) => !p.online && p.status === 'approved');
  return (
    <>
      {!room.connected && room.joined && <Note icon="offline">{t('room.reconnecting')}</Note>}
      {(sending || isReceiving(room)) && (
        <KeepOpenNote activity={sending ? 'sending' : 'receiving'} keepAwake={settings.keepAwake} />
      )}
      {sending && away.length > 0 && (
        <Note icon="offline">
          {t('room.peerAway', { name: away.map((p) => p.name).join(', ') })}
        </Note>
      )}
    </>
  );
}

interface OpenSheetProps {
  room: RoomState;
  open: NonNullable<Open>;
  setOpen: (open: Open) => void;
  onClose: () => void;
}

function OpenSheet({ room, open, setOpen, onClose }: OpenSheetProps) {
  switch (open.kind) {
    case 'qr':
      return <QrSheet room={room} onClose={onClose} />;
    case 'invite':
      return <InviteSheet room={room} onClose={onClose} />;
    case 'leave':
      return <LeaveSheet room={room} onClose={onClose} />;
    case 'stop':
      return <StopSendingSheet room={room} onClose={onClose} />;
    case 'keepOpen':
      return <KeepOpenSheet onClose={onClose} />;
    case 'settings':
      return (
        <RoomSettingsSheet
          room={room}
          onClose={onClose}
          onInvite={() => {
            setOpen({ kind: 'invite' });
          }}
          onLeave={() => {
            setOpen({ kind: 'leave' });
          }}
        />
      );
    case 'peer': {
      const peer = room.peers.find((p) => p.peerId === open.peerId);
      return peer === undefined ? null : <PeerSheet room={room} peer={peer} onClose={onClose} />;
    }
  }
}
