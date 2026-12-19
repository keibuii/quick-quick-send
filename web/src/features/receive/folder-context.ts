import { createContext, use, useSyncExternalStore } from 'react';

import type { Folder, SaveFolder } from './save-folder';

export const SaveFolderContext = createContext<SaveFolder | null>(null);

export function useSaveFolder(): { store: SaveFolder; folder: Folder | null } {
  const store = use(SaveFolderContext);
  if (store === null) {
    throw new Error('SaveFolderContext is missing');
  }
  return { store, folder: useSyncExternalStore(store.subscribe, store.get) };
}
