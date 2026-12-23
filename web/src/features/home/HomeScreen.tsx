import type { ReactNode } from 'react';

import type { SavedRoom } from '../../core/client';
import { t } from '../../lib/i18n';
import { Button, IconButton } from '../../ui/controls';
import { Icon } from '../../ui/Icon';
import { Header, Spacer } from '../../ui/layout';
import { AppName } from '../../ui/Logo';
import { useRoomStore } from '../room/context';
import './home.css';

interface HomeScreenProps {
  onCreate: () => void;
  onScan: () => void;
  onEnterCode: () => void;
  onSettings: () => void;
  /** News about the last room. */
  children?: ReactNode;
}

export function HomeScreen(props: HomeScreenProps) {
  const { onCreate, onScan, onEnterCode, onSettings, children } = props;
  return (
    <main className="screen">
      <HomeHeader onSettings={onSettings} />
      {children}
      <div className="start">
        <button type="button" className="start-main" onClick={onCreate}>
          <Icon name="plus" />
          {t('home.createRoom')}
        </button>
        <button type="button" onClick={onScan}>
          <Icon name="qr" />
          {t('home.scan')}
        </button>
      </div>
      <div className="actions">
        <Button quiet icon="pen" onClick={onEnterCode}>
          {t('home.enterCode')}
        </Button>
      </div>
    </main>
  );
}

interface SavedRoomScreenProps {
  room: SavedRoom;
  onReturn: () => void;
  onLeft: () => void;
  onSettings: () => void;
}

/** The app was closed or reloaded while in a room: one room at a time, so decide about it first. */
export function SavedRoomScreen({ room, onReturn, onLeft, onSettings }: SavedRoomScreenProps) {
  const store = useRoomStore();
  const leave = async () => {
    onLeft();
    await store.forget(room.roomCode);
  };
  return (
    <main className="screen">
      <HomeHeader onSettings={onSettings} />
      <Spacer />
      <div className="message">
        <div className="room-badge">{room.roomCode}</div>
        <h2>{t('saved.title')}</h2>
      </div>
      <Spacer />
      <div className="stack">
        <Button icon="back" onClick={onReturn}>
          {t('saved.return')}
        </Button>
        <Button quiet icon="leave" onClick={() => void leave()}>
          {t(room.role === 'host' ? 'roomSettings.close' : 'room.leave')}
        </Button>
      </div>
    </main>
  );
}

function HomeHeader({ onSettings }: Pick<HomeScreenProps, 'onSettings'>) {
  return (
    <Header logo title={<AppName />}>
      <IconButton icon="gear" label={t('home.settings')} onClick={onSettings} />
    </Header>
  );
}
