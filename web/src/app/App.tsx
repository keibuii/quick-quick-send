import { useState } from 'react';

import { useRoom } from '../features/room/context';
import type { RoomTarget } from '../features/room/invite-url';
import type { SavedRooms } from '../features/room/store';
import { useSettings } from '../features/settings/context';
import { Lobby } from './Lobby';
import { RoomScreen } from './RoomScreen';
import { useAppUpdate } from './use-app-update';

/** What the app found when it opened; dealt with once. */
export interface Entry extends SavedRooms {
  /** The room link it was opened with. */
  target: RoomTarget | null;
}

const NOTHING: Entry = { target: null, saved: null, ended: null };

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
