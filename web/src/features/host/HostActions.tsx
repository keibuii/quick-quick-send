import { formatClock } from '../../lib/format-time';
import { t } from '../../lib/i18n';
import { Button, IconButton } from '../../ui/controls';
import { Fact } from '../../ui/layout';
import { useRoomStore } from '../room/context';
import { roomUrl } from '../room/invite-url';
import { isSending } from '../room/progress';
import type { OutgoingFile, Peer, RoomState } from '../room/state';
import { useCopy } from '../room/use-copy';
import { useSecondsLeft } from '../room/use-now';

interface HostActionsProps {
  room: RoomState;
  onPick: () => void;
  onShowQr: () => void;
  onStop: () => void;
}

/** The one thing to do next: approve someone, stop waiting, invite, or send. */
export function HostActions({ room, onPick, onShowQr, onStop }: HostActionsProps) {
  const candidate = room.peers.find((p) => p.status === 'waiting' && p.online);
  if (candidate !== undefined) {
    return <Approval peer={candidate} />;
  }
  const counting = [...room.outgoing.values()].filter((f) => f.startsAt !== null && !f.stopped);
  if (counting.length > 0) {
    return <StartNow room={room} files={counting} onStop={onStop} />;
  }
  if (room.peers.length === 0) {
    return <InviteActions room={room} onPick={onPick} onShowQr={onShowQr} />;
  }
  const sending = isSending(room);
  return (
    <div className="actions">
      {sending && <IconButton icon="close" label={t('stop.title')} onClick={onStop} />}
      <Button icon="plus" quiet={sending} onClick={onPick}>
        {t(sendLabel(room, sending))}
      </Button>
    </div>
  );
}

function sendLabel(room: RoomState, sending: boolean) {
  if (sending) {
    return 'room.addFiles';
  }
  return room.outgoing.size > 0 ? 'send.more' : 'room.pickFiles';
}

function Approval({ peer }: { peer: Peer }) {
  const store = useRoomStore();
  const { peerId, name, sas } = peer;
  return (
    <section className="stack" aria-label={name}>
      <div className="facts">
        <h2>{name}</h2>
        <span className="sas">{sas.join(' ')}</span>
      </div>
      <p className="soft small">{t('approve.hint', { name })}</p>
      <div className="actions">
        <IconButton
          icon="close"
          label={t('approve.no')}
          onClick={() => void store.approve(peerId, false)}
        />
        <Button icon="check" onClick={() => void store.approve(peerId, true)}>
          {t('approve.yes')}
        </Button>
      </div>
    </section>
  );
}

interface StartNowProps {
  room: RoomState;
  files: readonly OutgoingFile[];
  onStop: () => void;
}

/** Some accepted; the rest get a little time before sending starts without them. */
function StartNow({ room, files, onStop }: StartNowProps) {
  const store = useRoomStore();
  const deadline = Math.min(...files.map((f) => f.startsAt ?? Infinity));
  const seconds = useSecondsLeft(deadline);
  const silent = room.peers.filter((p) =>
    files.some((f) => f.targets.get(p.peerId)?.state === 'pending'),
  );
  return (
    <div className="stack">
      <div className="facts">
        <span>{t('send.waitingFor', { names: silent.map((p) => p.name).join(', ') })}</span>
        <Fact icon="clock" label={t('room.timeLeft')}>
          {formatClock(seconds ?? 0)}
        </Fact>
      </div>
      <div className="actions">
        <IconButton icon="close" label={t('stop.title')} onClick={onStop} />
        <Button icon="send" onClick={() => void store.startNow(files.map((f) => f.info.fileId))}>
          {t('send.now')}
        </Button>
      </div>
    </div>
  );
}

function InviteActions({ room, onPick, onShowQr }: Omit<HostActionsProps, 'onStop'>) {
  const { copied, copy } = useCopy();
  const { roomCode, code } = room;
  return (
    <div className="stack">
      <div className="actions">
        <Button icon="qr" onClick={onShowQr}>
          {t('room.showQr')}
        </Button>
        {code?.enabled === true && (
          <Button
            quiet
            icon={copied ? 'check' : 'link'}
            onClick={() => {
              const credential = { kind: 'link' as const, secret: code.secret };
              copy(roomUrl(location.origin, { roomCode, credential }));
            }}
          >
            {t(copied ? 'room.linkCopied' : 'room.copyLink')}
          </Button>
        )}
      </div>
      <Button quiet icon="plus" onClick={onPick}>
        {t('room.pickFiles')}
      </Button>
    </div>
  );
}
