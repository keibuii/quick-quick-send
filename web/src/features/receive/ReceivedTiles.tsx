import { useState } from 'react';

import type { FileId } from '../../core/protocol';
import { t } from '../../lib/i18n';
import { FileTile } from '../../ui/FileTile';
import { useRoomStore } from '../room/context';
import { receivedFiles } from '../room/progress';
import type { RoomState } from '../room/state';
import './receive.css';
import { SaveListSheet } from './SaveListSheet';
import { useReceivedFile } from './use-received-file';

const MAX_TILES = 12;

/** The newest files that arrived, so photos show up as they come in; a tap lists them all. */
export function ReceivedTiles({ room }: { room: RoomState }) {
  const store = useRoomStore();
  const [listed, setListed] = useState(false);
  const received = receivedFiles(room);
  return (
    <div className="received-tiles">
      <ul className="tiles compact">
        {received.slice(-MAX_TILES).map(({ info }) => (
          <ReceivedTile key={info.fileId} roomCode={room.roomCode} fileId={info.fileId} />
        ))}
      </ul>
      {received.length > 0 && (
        <button
          type="button"
          className="cover"
          aria-label={t('receive.each')}
          title={t('receive.each')}
          onClick={() => {
            setListed(true);
          }}
        />
      )}
      {listed && (
        <SaveListSheet
          roomCode={room.roomCode}
          files={received}
          onSaved={(ids) => {
            void store.markSaved(room.roomCode, ids);
          }}
          onClose={() => {
            setListed(false);
          }}
        />
      )}
    </div>
  );
}

function ReceivedTile({ roomCode, fileId }: { roomCode: string; fileId: FileId }) {
  const file = useReceivedFile(roomCode, fileId);
  return <li>{file !== null && <FileTile file={file} />}</li>;
}
