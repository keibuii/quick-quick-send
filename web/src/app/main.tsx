import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';

import { RoomStoreContext } from '../features/room/context';
import { parseRoomUrl, type RoomTarget } from '../features/room/invite-url';
import { RoomStore } from '../features/room/store';
import { SettingsContext } from '../features/settings/context';
import { detectDeviceName } from '../lib/device';
import { browserStorage, SettingsStore } from '../lib/settings';
import '../ui/ui.css';
import { startTransferWorker } from '../workers/start';
import { App } from './App';
import { ConnectingScreen } from './ConnectingScreen';
import './app.css';
import { RELAY_ORIGIN } from './config';

/** A quick answer needs no waiting screen, which would only flash. */
const WAIT_BEFORE_NOTE_MS = 300;

/** Takes the secret out of the address bar, where it could be seen or shared by accident. */
function takeRoomLink(): RoomTarget | null {
  const target = parseRoomUrl(location.href);
  if (location.pathname !== '/') {
    history.replaceState(null, '', '/');
  }
  return target;
}

async function start(root: HTMLElement): Promise<void> {
  const target = takeRoomLink();
  const settings = new SettingsStore(browserStorage());
  const defaultName = await detectDeviceName(navigator);
  const rooms = new RoomStore(startTransferWorker(), {
    relay: RELAY_ORIGIN,
    deviceName: () => settings.get().deviceName || defaultName,
  });
  const syncLanguage = () => {
    document.documentElement.lang = settings.get().locale;
  };
  syncLanguage();
  settings.subscribe(syncLanguage);
  const app = createRoot(root);
  // Asking about a saved room takes seconds when the relay does not answer.
  const waiting = setTimeout(() => {
    app.render(<ConnectingScreen />);
  }, WAIT_BEFORE_NOTE_MS);
  const found = await rooms.savedRoom();
  clearTimeout(waiting);
  app.render(
    <StrictMode>
      <SettingsContext value={{ store: settings, defaultName }}>
        <RoomStoreContext value={rooms}>
          <App found={{ target, ...found }} />
        </RoomStoreContext>
      </SettingsContext>
    </StrictMode>,
  );
}

const root = document.getElementById('root');
if (!root) {
  throw new Error('index.html has no #root element');
}
void start(root);
