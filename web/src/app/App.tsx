import { useState } from 'react';

import type { SavedRoom } from '../core/client';
import { useRoom } from '../features/room/context';
import type { RoomTarget } from '../features/room/invite-url';
import { useSettings } from '../features/settings/context';
import { Lobby } from './Lobby';
import { RoomScreen } from './RoomScreen';
import { useAppUpdate } from './use-app-update';

/** What the app found when it opened; dealt with once. */
export interface Entry {
  /** The room link it was opened with. */
  target: RoomTarget | null;
  /** A room this device was in before a reload. */
  saved: SavedRoom | null;
}

const NOTHING: Entry = { target: null, saved: null };

export function App({ found }: { found: Entry }) {
  // Any change of language re-renders everything below.
  useSettings();
  const [entry, setEntry] = useState(found);
  const [atHome, setAtHome] = useState(false);
  const room = useRoom();
  useAppUpdate(room === null && atHome);
  if (room !== null) {
    return <RoomScreen room={room} />;
  }
  return (
    <Lobby
      entry={entry}
      onEntered={() => {
        setEntry(NOTHING);
      }}
      onHome={setAtHome}
    />
  );
}
