import { createContext, use, useSyncExternalStore } from 'react';

import type { Settings, SettingsStore } from '../../lib/settings';

export interface SettingsContextValue {
  store: SettingsStore;
  /** Shown to others while the user has not chosen a name. */
  defaultName: string;
}

export const SettingsContext = createContext<SettingsContextValue | null>(null);

export function useSettings(): SettingsContextValue & { settings: Settings } {
  const context = use(SettingsContext);
  if (context === null) {
    throw new Error('SettingsContext is missing');
  }
  const { store } = context;
  return { ...context, settings: useSyncExternalStore(store.subscribe, store.get) };
}
