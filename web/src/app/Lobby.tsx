import { useEffect, useState } from 'react';

import type { CommandFailure, SavedRoom } from '../core/client';
import { ClosedRoomNote } from '../features/home/ClosedRoomNote';
import { HomeScreen, SavedRoomScreen } from '../features/home/HomeScreen';
import { CodeScreen } from '../features/join/CodeScreen';
import { ConfirmScreen, SwitchRoomScreen } from '../features/join/ConfirmScreen';
import { ScanScreen } from '../features/join/ScanScreen';
import { ReceivedFilesScreen } from '../features/receive/ReceivedFilesScreen';
import { useRoomStore } from '../features/room/context';
import { entryErrorText } from '../features/room/errors';
import type { RoomTarget } from '../features/room/invite-url';
import type { EndedRoom } from '../features/room/store';
import {
  DeviceNameScreen,
  HelpScreen,
  LanguageScreen,
  SettingsScreen,
  type SettingsPage,
} from '../features/settings/SettingsScreens';
import { t } from '../lib/i18n';
import { Button } from '../ui/controls';
import { Message } from '../ui/layout';
import type { Entry } from './App';
import { ConnectingScreen } from './ConnectingScreen';
import { useScreens } from './use-screens';

type Screen =
  | { name: 'home' | 'scan' | 'settings' | SettingsPage }
  | { name: 'code'; cameraBlocked: boolean }
  | { name: 'confirm'; target: RoomTarget }
  | { name: 'closedRoomFiles'; roomCode: string }
  | { name: 'failed'; code: CommandFailure['code'] };

const HOME: Screen = { name: 'home' };

interface LobbyProps {
  entry: Entry;
  onEntered: () => void;
  /** Whether the home screen is showing, where nothing is under way and nothing is left to read. */
  onHome: (showing: boolean) => void;
}

/** Everything before a room. */
export function Lobby({ entry, onEntered, onHome }: LobbyProps) {
  const { target, ended } = entry;
  const store = useRoomStore();
  const screens = useScreens<Screen>(target === null ? HOME : { name: 'confirm', target });
  const [saved, setSaved] = useState(entry.saved);
  const [busy, setBusy] = useState(false);
  const atHome = screens.screen.name === 'home' && !busy && ended === null;
  useEffect(() => {
    onHome(atHome);
    return () => {
      onHome(false);
    };
  }, [atHome, onHome]);
  const enter = async (opening: Promise<CommandFailure | null>) => {
    setBusy(true);
    const failure = await opening;
    setBusy(false);
    if (failure === null) {
      onEntered();
    } else {
      screens.open({ name: 'failed', code: failure.code });
    }
  };
  const forget = () => {
    setSaved(null);
  };
  if (busy) {
    return <ConnectingScreen />;
  }
  return (
    <LobbyScreen
      screens={screens}
      saved={saved}
      ended={ended}
      onCreate={() => void enter(store.create())}
      onJoin={(chosen) => void enter(store.join(chosen))}
      onForgotten={forget}
      onReturn={(room) => {
        forget();
        screens.reset(HOME);
        void enter(store.resume(room));
      }}
    />
  );
}

interface LobbyScreenProps {
  screens: ReturnType<typeof useScreens<Screen>>;
  saved: SavedRoom | null;
  ended: EndedRoom | null;
  onCreate: () => void;
  onJoin: (target: RoomTarget) => void;
  onReturn: (room: SavedRoom) => void;
  /** The saved room has been left. */
  onForgotten: () => void;
}

function LobbyScreen(props: LobbyScreenProps) {
  const { screen, open, replace, back } = props.screens;
  const confirm = (target: RoomTarget) => {
    open({ name: 'confirm', target });
  };
  const enterCode = () => {
    open({ name: 'code', cameraBlocked: false });
  };
  switch (screen.name) {
    case 'home':
      return <Home {...props} onEnterCode={enterCode} />;
    case 'scan':
      return (
        <ScanScreen
          onBack={back}
          onFound={confirm}
          onEnterCode={enterCode}
          onBlocked={() => {
            // Going back to the scan would only be blocked again.
            replace({ name: 'code', cameraBlocked: true });
          }}
        />
      );
    case 'code':
      return <CodeScreen cameraBlocked={screen.cameraBlocked} onBack={back} onEntered={confirm} />;
    case 'confirm':
      return <Confirm {...props} target={screen.target} />;
    case 'failed':
      return <FailedScreen code={screen.code} onRetry={back} />;
    case 'settings':
      return (
        <SettingsScreen
          onBack={back}
          onOpen={(name) => {
            open({ name });
          }}
        />
      );
    case 'deviceName':
      return <DeviceNameScreen onBack={back} />;
    case 'language':
      return <LanguageScreen onBack={back} />;
    case 'receivedFiles':
      return <ReceivedFilesScreen onBack={back} />;
    case 'closedRoomFiles':
      return <ReceivedFilesScreen onBack={back} showing={screen.roomCode} />;
    case 'help':
      return <HelpScreen onBack={back} />;
  }
}

function Home(props: LobbyScreenProps & { onEnterCode: () => void }) {
  const { screens, saved, ended, onCreate, onReturn, onForgotten, onEnterCode } = props;
  const openSettings = () => {
    screens.open({ name: 'settings' });
  };
  if (saved !== null) {
    return (
      <SavedRoomScreen
        room={saved}
        onReturn={() => {
          onReturn(saved);
        }}
        onLeft={onForgotten}
        onSettings={openSettings}
      />
    );
  }
  return (
    <HomeScreen
      onCreate={onCreate}
      onScan={() => {
        screens.open({ name: 'scan' });
      }}
      onEnterCode={onEnterCode}
      onSettings={openSettings}
    >
      {ended !== null && (
        <ClosedRoomNote
          room={ended}
          onViewFiles={() => {
            screens.open({ name: 'closedRoomFiles', roomCode: ended.roomCode });
          }}
        />
      )}
    </HomeScreen>
  );
}

function Confirm(props: LobbyScreenProps & { target: RoomTarget }) {
  const { screens, saved, target, onJoin, onReturn, onForgotten } = props;
  if (saved !== null) {
    return (
      <SwitchRoomScreen
        current={saved}
        next={target}
        onStay={() => {
          onReturn(saved);
        }}
        onSwitched={onForgotten}
      />
    );
  }
  return (
    <ConfirmScreen
      target={target}
      onJoin={() => {
        onJoin(target);
      }}
      onCancel={() => {
        screens.reset(HOME);
      }}
    />
  );
}

function FailedScreen({ code, onRetry }: { code: CommandFailure['code']; onRetry: () => void }) {
  const { title, text } = entryErrorText(code);
  return (
    <main className="screen">
      <Message warning icon="alert" title={t(title)}>
        {t(text)}
      </Message>
      <div className="actions">
        <Button icon="retry" onClick={onRetry}>
          {t('common.retry')}
        </Button>
      </div>
    </main>
  );
}
