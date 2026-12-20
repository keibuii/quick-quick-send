import { useState } from 'react';

import type { FileId } from '../../core/protocol';
import type { FileInfo } from '../../core/session';
import { useRoomStore } from '../room/context';
import { handOver } from './hand-over';

export interface SavableFile {
  info: FileInfo;
  saved: boolean;
}

export interface SaveTarget {
  roomCode: string;
  files: readonly SavableFile[];
  onSaved: (fileIds: readonly FileId[]) => void;
}

export function idsOf(files: readonly SavableFile[]): FileId[] {
  return files.map((f) => f.info.fileId);
}

/**
 * Nothing here blocks saving again: a share sheet or download that the user
 * cancels may never answer.
 */
export function useSave({ roomCode, files, onSaved }: SaveTarget) {
  const rooms = useRoomStore();
  const [failed, setFailed] = useState(false);
  const [zipping, setZipping] = useState(false);

  const pass = async (opened: readonly (File | null)[], ids: readonly FileId[]) => {
    const found = opened.filter((f) => f !== null);
    const outcome = found.length === opened.length ? await handOver(found) : 'failed';
    if (outcome === 'done') {
      onSaved(ids);
    }
    setFailed(outcome === 'failed');
  };
  return {
    failed,
    zipping,
    clearFailure: () => {
      setFailed(false);
    },
    save: async (ids: readonly FileId[]) => {
      setFailed(false);
      await pass(await Promise.all(ids.map((id) => rooms.openReceived(roomCode, id))), ids);
    },
    zip: async () => {
      const ids = idsOf(files);
      setFailed(false);
      setZipping(true);
      const archive = await rooms.zipReceived(roomCode, ids);
      setZipping(false);
      await pass([archive], ids);
    },
  };
}

export type SaveActions = ReturnType<typeof useSave>;
