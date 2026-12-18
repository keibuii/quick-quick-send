import { useEffect, useState } from 'react';

import type { FileId } from '../../core/protocol';
import { FileTile } from '../../ui/FileTile';
import { useRoomStore } from '../room/context';
import type { RoomState } from '../room/state';

const MAX_TILES = 12;

/** The newest files that arrived, so photos show up as they come in. */
export function ReceivedTiles({ room }: { room: RoomState }) {
  const received = [...room.incoming.values()].filter((f) => f.state === 'received');
  return (
    <ul className="tiles compact">
      {received.slice(-MAX_TILES).map(({ info }) => (
        <ReceivedTile key={info.fileId} roomCode={room.roomCode} fileId={info.fileId} />
      ))}
    </ul>
  );
}

function ReceivedTile({ roomCode, fileId }: { roomCode: string; fileId: FileId }) {
  const store = useRoomStore();
  const [file, setFile] = useState<File | null>(null);
  useEffect(() => {
    let current = true;
    void store.openReceived(roomCode, fileId).then((opened) => {
      if (current) {
        setFile(opened);
      }
    });
    return () => {
      current = false;
    };
  }, [store, roomCode, fileId]);
  return <li>{file !== null && <FileTile file={file} />}</li>;
}
