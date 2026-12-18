import { createContext, use, useSyncExternalStore } from 'react';

import type { RoomState } from './state';
import type { RoomStore } from './store';

export const RoomStoreContext = createContext<RoomStore | null>(null);

export function useRoomStore(): RoomStore {
  const store = use(RoomStoreContext);
  if (store === null) {
    throw new Error('RoomStoreContext is missing');
  }
  return store;
}

export function useRoom(): RoomState | null {
  const store = useRoomStore();
  return useSyncExternalStore(store.subscribe, store.get);
}
