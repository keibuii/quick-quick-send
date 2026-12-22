import { t } from '../../lib/i18n';
import { Icon } from '../../ui/Icon';
import { Fact, Ring } from '../../ui/layout';
import { initial, seatColor } from '../room/colors';
import { isSending, peerProgress, percent, sendProgress, type Progress } from '../room/progress';
import type { Peer, RoomState } from '../room/state';
import './round-table.css';

const DEFAULT_SEATS = 5;

/** Percent of the table's box: the first seat on top, the rest clockwise. */
function seatPosition(seat: number, seats: number) {
  const angle = (seat / seats) * 2 * Math.PI;
  return {
    left: `${String(50 + 37 * Math.sin(angle))}%`,
    top: `${String(50 - 38 * Math.cos(angle))}%`,
  };
}

interface RoundTableProps {
  room: RoomState;
  onOpenPeer: (peerId: number) => void;
  onStop: () => void;
}

/** The room as the host sees it: this device in the middle, members around it. */
export function RoundTable({ room, onOpenPeer, onStop }: RoundTableProps) {
  const seats = room.limits?.max_receivers ?? DEFAULT_SEATS;
  const total = sendProgress(room);
  return (
    <div className="table">
      <Ring className="table-top" percent={percent(total)}>
        {total.files === 0 ? <RoomCode room={room} /> : <Total progress={total} />}
      </Ring>
      {isSending(room) && (
        <button
          type="button"
          className="table-stop"
          aria-label={t('stop.title')}
          title={t('stop.title')}
          onClick={onStop}
        >
          <Icon name="close" />
        </button>
      )}
      <ul>
        {Array.from({ length: seats }, (_, seat) => {
          const peer = room.peers.find((p) => p.seat === seat);
          return (
            <li key={seat} className="seat" style={seatPosition(seat, seats)}>
              {peer === undefined ? (
                <div className="avatar empty">
                  <Icon name="plus" label={t('room.emptySeat')} />
                </div>
              ) : (
                <Seat
                  peer={peer}
                  progress={peerProgress(room, peer.peerId)}
                  onOpen={() => {
                    onOpenPeer(peer.peerId);
                  }}
                />
              )}
            </li>
          );
        })}
      </ul>
    </div>
  );
}

function RoomCode({ room }: { room: RoomState }) {
  return (
    <>
      <strong className="table-code">{room.roomCode}</strong>
      {room.code?.enabled === true && <strong className="table-code">{room.code.pin}</strong>}
    </>
  );
}

function Total({ progress }: { progress: Progress }) {
  const done = progress.files === progress.filesDone;
  return (
    <>
      <Icon name={done ? 'check' : 'up'} label={t('room.sent')} />
      <strong className="table-percent">{percent(progress)}%</strong>
      <Fact icon="file" label={t('room.fileCount')}>
        {progress.filesDone}/{progress.files}
      </Fact>
    </>
  );
}

interface SeatProps {
  peer: Peer;
  progress: Progress;
  onOpen: () => void;
}

function Seat({ peer, progress, onOpen }: SeatProps) {
  const value = percent(progress);
  return (
    <button
      type="button"
      className="seat-button"
      aria-label={t('room.peerDetails', { name: peer.name })}
      onClick={onOpen}
    >
      <Ring className="avatar" percent={value} color={seatColor(peer.seat, peer.online)}>
        {initial(peer.name)}
      </Ring>
      <b className="seat-name">{peer.name}</b>
      <SeatStatus peer={peer} progress={progress} />
    </button>
  );
}

function SeatStatus({ peer, progress }: Omit<SeatProps, 'onOpen'>) {
  if (!peer.online) {
    return <Icon name="offline" label={t('peer.away')} />;
  }
  if (peer.status !== 'approved') {
    return <Icon name="clock" label={t('room.waiting')} />;
  }
  if (progress.files === progress.filesDone) {
    return <Icon name="check" label={t('common.done')} />;
  }
  return (
    <span>
      {progress.filesDone}/{progress.files}
    </span>
  );
}
