import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';

import { SaveFolderContext } from '../features/receive/folder-context';
import { browserFolderPicker, SaveFolder } from '../features/receive/save-folder';
import { RoomStoreContext } from '../features/room/context';
import { parseRoomUrl, type RoomTarget } from '../features/room/invite-url';
import { RoomStore } from '../features/room/store';
import { SettingsContext } from '../features/settings/context';
import { detectDeviceName } from '../lib/device';
import { browserStorage, SettingsStore } from '../lib/settings';
import '../ui/ui.css';
import { startTransferWorker } from '../workers/start';
import { App } from './App';
import './app.css';
import { RELAY_ORIGIN } from './config';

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
  const worker = startTransferWorker();
  const saveFolder = new SaveFolder(worker, browserFolderPicker());
  const rooms = new RoomStore(worker, {
    relay: RELAY_ORIGIN,
    deviceName: () => settings.get().deviceName || defaultName,
  });
  const syncLanguage = () => {
    document.documentElement.lang = settings.get().locale;
  };
  syncLanguage();
  settings.subscribe(syncLanguage);
  const [saved] = await Promise.all([rooms.savedRoom(), saveFolder.load()]);
  createRoot(root).render(
    <StrictMode>
      <SettingsContext value={{ store: settings, defaultName }}>
        <RoomStoreContext value={rooms}>
          <SaveFolderContext value={saveFolder}>
            <App found={{ target, saved }} />
          </SaveFolderContext>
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
