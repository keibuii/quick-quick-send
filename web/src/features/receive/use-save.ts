import { useEffect, useState } from 'react';

import type { FileId } from '../../core/protocol';
import type { FileInfo } from '../../core/session';
import { isIos } from '../../lib/device';
import { useRoomStore } from '../room/context';
import type { SaveStatus } from '../room/state';
import { useSaveFolder } from './folder-context';
import { download, share } from './hand-over';

export interface SavableFile {
  info: FileInfo;
  saved: SaveStatus;
}

export interface SaveTarget {
  roomCode: string;
  files: readonly SavableFile[];
  onStatus: (fileIds: readonly FileId[], status: SaveStatus) => void;
}

/** `share`: iPhone and iPad. `folder`: Chrome and Edge. `browser`: one download per tap. */
export type SaveWay = 'share' | 'folder' | 'browser';

export function useSave({ roomCode, files, onStatus }: SaveTarget) {
  const rooms = useRoomStore();
  const { store: folderStore } = useSaveFolder();
  const [failed, setFailed] = useState(false);
  const canWriteFolder: SaveWay = folderStore.supported ? 'folder' : 'browser';
  const way: SaveWay = isIos(navigator) ? 'share' : canWriteFolder;

  const restore = (ids: readonly FileId[]) => {
    for (const { info, saved } of files.filter((f) => ids.includes(f.info.fileId))) {
      onStatus([info.fileId], saved);
    }
  };
  const writeAll = async (ids: readonly FileId[]) => {
    setFailed(false);
    onStatus(ids, 'saving');
    let complete = true;
    for (const id of ids) {
      const file = await rooms.openReceived(roomCode, id);
      if (file !== null && (await folderStore.write(file))) {
        onStatus([id], 'folder');
      } else {
        complete = false;
        restore([id]);
      }
    }
    if (!complete) {
      setFailed(true);
      await folderStore.forgetIfGone();
    }
  };
  return {
    way,
    failed,
    writeAll,
    /** After a tap: the browser may want to ask for access again. */
    toFolder: async (ids: readonly FileId[]) => {
      if (await folderStore.open()) {
        await writeAll(ids);
      } else {
        setFailed(true);
      }
    },
    /** To the share sheet, or as a download where there is none. */
    handOver: async (ids: readonly FileId[]) => {
      setFailed(false);
      onStatus(ids, 'saving');
      const opened = await Promise.all(ids.map((id) => rooms.openReceived(roomCode, id)));
      // The share sheet may never answer, e.g. after cancelling in "Save to
      // Files": the buttons must not wait for it.
      restore(ids);
      const outcome = await handOverFiles(opened, way);
      if (outcome === 'done') {
        onStatus(ids, 'handed_over');
      }
      setFailed(outcome === 'failed');
    },
    zip: async () => {
      const ids = files.map((f) => f.info.fileId);
      setFailed(false);
      onStatus(ids, 'saving');
      const archive = await rooms.zipReceived(roomCode, ids);
      if (archive === null) {
        restore(ids);
        setFailed(true);
        return;
      }
      download(archive);
      onStatus(ids, 'handed_over');
    },
  };
}

export type SaveActions = ReturnType<typeof useSave>;

async function handOverFiles(
  opened: readonly (File | null)[],
  way: SaveWay,
): Promise<'done' | 'closed' | 'failed'> {
  const files = opened.filter((f) => f !== null);
  if (files.length < opened.length) {
    return 'failed';
  }
  const shared = way === 'share' ? await share(files) : 'unavailable';
  if (shared !== 'unavailable') {
    return shared === 'shared' ? 'done' : 'closed';
  }
  const [only] = files;
  if (only === undefined || files.length > 1) {
    return 'failed';
  }
  download(only);
  return 'done';
}

/** Writes files to the folder as they arrive, while that needs no question. */
export function useAutoSave(
  enabled: boolean,
  files: readonly SavableFile[],
  { failed, writeAll }: SaveActions,
): void {
  const { store, folder } = useSaveFolder();
  const unsaved = files.filter((f) => f.saved === 'unsaved').map((f) => f.info.fileId);
  const saving = files.some((f) => f.saved === 'saving');
  const due = enabled && folder !== null && !failed && !saving && unsaved.length > 0;
  useEffect(() => {
    if (!due) {
      return undefined;
    }
    let current = true;
    void store.isOpen().then((open) => {
      if (current && open) {
        void writeAll(unsaved);
      }
    });
    return () => {
      current = false;
    };
  });
}
