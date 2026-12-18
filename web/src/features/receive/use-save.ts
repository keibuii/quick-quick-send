import { useState } from 'react';

import type { FileId } from '../../core/protocol';
import { isIos } from '../../lib/device';
import { useRoomStore } from '../room/context';
import { saveFiles } from './save-files';

export type SaveState = 'idle' | 'saving' | 'failed';

export interface SaveAction {
  state: SaveState;
  save: (roomCode: string, fileIds: readonly FileId[]) => Promise<void>;
}

/** Saves received files to the device and marks them in the open room. */
export function useSave(): SaveAction {
  const store = useRoomStore();
  const [state, setState] = useState<SaveState>('idle');
  const save = async (roomCode: string, fileIds: readonly FileId[]) => {
    setState('saving');
    const opened = await Promise.all(fileIds.map((id) => store.openReceived(roomCode, id)));
    const files = opened.filter((f) => f !== null);
    const saved =
      files.length === fileIds.length && (await saveFiles(files, { shareFirst: isIos(navigator) }));
    if (saved) {
      store.markSaved(fileIds);
    }
    setState(files.length === fileIds.length ? 'idle' : 'failed');
  };
  return { state, save };
}
