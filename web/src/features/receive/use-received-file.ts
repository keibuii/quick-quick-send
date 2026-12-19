import { useEffect, useState } from 'react';

import type { FileId } from '../../core/protocol';
import { useRoomStore } from '../room/context';

/** Opened ahead of time, so that a tap can use it while it still counts as a tap. */
export function useReceivedFile(roomCode: string, fileId: FileId): File | null {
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
  return file;
}
