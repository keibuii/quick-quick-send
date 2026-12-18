import { useEffect, useRef, useState } from 'react';

import { t } from '../../lib/i18n';
import { Button } from '../../ui/controls';
import { Header } from '../../ui/layout';
import { parseRoomUrl, type RoomTarget } from '../room/invite-url';
import { readCodes, startCamera } from './qr-camera';
import './join.css';

interface ScanScreenProps {
  onBack: () => void;
  onFound: (target: RoomTarget) => void;
  onEnterCode: () => void;
  /** No camera, or not allowed. */
  onBlocked: () => void;
}

export function ScanScreen({ onBack, onFound, onEnterCode, onBlocked }: ScanScreenProps) {
  const video = useRef<HTMLVideoElement>(null);
  const [foreign, setForeign] = useState(false);
  const callbacks = useRef({ onFound, onBlocked });
  useEffect(() => {
    callbacks.current = { onFound, onBlocked };
  });
  useEffect(() => {
    const element = video.current;
    const stopper = new AbortController();
    const onText = (text: string) => {
      const target = parseRoomUrl(text);
      setForeign(target === null);
      if (target !== null) {
        stopper.abort();
        callbacks.current.onFound(target);
      }
    };
    const scan = async (player: HTMLVideoElement) => {
      await startCamera(player, stopper.signal);
      await readCodes(player, stopper.signal, onText);
    };
    if (element !== null) {
      scan(element).catch(() => {
        if (!stopper.signal.aborted) {
          callbacks.current.onBlocked();
        }
      });
    }
    return () => {
      stopper.abort();
    };
  }, []);
  return (
    <main className="screen">
      <Header title={t('scan.title')} back={{ label: t('common.back'), onClick: onBack }} />
      <div className="camera">
        <video ref={video} muted playsInline />
        <div className="camera-frame" />
      </div>
      <p className="soft center" role="status">
        {t(foreign ? 'scan.notOurs' : 'scan.hint')}
      </p>
      <div className="actions">
        <Button quiet icon="pen" onClick={onEnterCode}>
          {t('home.enterCode')}
        </Button>
      </div>
    </main>
  );
}
