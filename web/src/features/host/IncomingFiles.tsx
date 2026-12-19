import { t } from '../../lib/i18n';
import { Header, Sheet } from '../../ui/layout';
import { OfferPicker } from '../receive/OfferPicker';
import { RoomSavePanel } from '../receive/SavePanel';
import { useRoomStore } from '../room/context';
import { offeredFiles, receiveProgress } from '../room/progress';
import type { RoomState } from '../room/state';
import { TransferLine } from '../room/TransferLine';

/** Files that members send back: offers on top, then progress and saving. */
export function IncomingFiles({ room }: { room: RoomState }) {
  const store = useRoomStore();
  const offers = offeredFiles(room);
  const from = offers[0]?.from;
  const fromOne = offers.filter((f) => f.from === from);
  const name = room.peers.find((p) => p.peerId === from)?.name ?? '';
  const title = t('offer.from', { name, count: fromOne.length });
  const decline = () =>
    void store.answerOffers(
      fromOne.map((f) => f.info.fileId),
      new Set(),
    );
  return (
    <>
      {room.peers.map(({ peerId, name: sender }) => {
        const progress = receiveProgress(room, peerId);
        return progress.files === progress.filesDone ? null : (
          <TransferLine
            key={peerId}
            label={t('receive.from', { name: sender })}
            progress={progress}
          />
        );
      })}
      <RoomSavePanel room={room} />
      {from !== undefined && (
        <Sheet key={from} label={title} onClose={decline}>
          <Header title={title} />
          <OfferPicker offers={fromOne} />
        </Sheet>
      )}
    </>
  );
}
