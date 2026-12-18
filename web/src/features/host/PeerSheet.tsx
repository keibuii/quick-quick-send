import { formatBytes } from '../../lib/format-bytes';
import { t } from '../../lib/i18n';
import { Button, IconButton } from '../../ui/controls';
import { Fact, Header, Note, Sheet } from '../../ui/layout';
import { useRoomStore } from '../room/context';
import { peerProgress, percent } from '../room/progress';
import type { Peer, RoomState } from '../room/state';
import { useTimeLeft } from '../room/use-time-left';

interface PeerSheetProps {
  room: RoomState;
  peer: Peer;
  onClose: () => void;
}

export function PeerSheet({ room, peer, onClose }: PeerSheetProps) {
  const store = useRoomStore();
  const progress = peerProgress(room, peer.peerId);
  const timeLeft = useTimeLeft(progress);
  const { name } = peer;
  return (
    <Sheet label={name} onClose={onClose}>
      <Header title={name}>
        <IconButton icon="close" label={t('common.close')} onClick={onClose} />
      </Header>
      {!peer.online && <Note icon="offline">{t('peer.away')}</Note>}
      {progress.files === 0 ? (
        <p className="soft">{t('peer.nothing', { name })}</p>
      ) : (
        <div className="figures">
          <Fact icon="down" label={t('room.received')}>
            <b>{percent(progress)}%</b>
          </Fact>
          <Fact icon="file" label={t('room.fileCount')}>
            <b>
              {progress.filesDone}/{progress.files}
            </b>
          </Fact>
          <Fact icon="disk" label={t('room.size')}>
            <b>
              {formatBytes(progress.bytesDone)} / {formatBytes(progress.bytes)}
            </b>
          </Fact>
          {timeLeft !== null && (
            <Fact icon="clock" label={t('room.timeLeft')}>
              <b>{timeLeft}</b>
            </Fact>
          )}
        </div>
      )}
      <div className="actions">
        <Button
          quiet
          icon="kick"
          onClick={() => {
            void store.kick(peer.peerId);
            onClose();
          }}
        >
          {t('peer.kick')}
        </Button>
      </div>
    </Sheet>
  );
}
