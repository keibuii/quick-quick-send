import { t } from '../../lib/i18n';
import { Button, IconButton } from '../../ui/controls';
import { Header, Note, Sheet } from '../../ui/layout';
import { formatCode, roomUrl } from '../room/invite-url';
import { canShareLinks, shareLink } from '../room/share-link';
import type { RoomState } from '../room/state';
import { useCopy } from '../room/use-copy';
import { QrCode } from './QrCode';

interface QrSheetProps {
  room: RoomState;
  onClose: () => void;
}

export function QrSheet({ room, onClose }: QrSheetProps) {
  const { copied, copy } = useCopy();
  const { roomCode, code } = room;
  const enabled = code?.enabled === true;
  const url = roomUrl(location.origin, {
    roomCode,
    credential: { kind: 'link', secret: code?.secret ?? '' },
  });
  const share = async () => {
    if (!(await shareLink(url))) {
      copy(url);
    }
  };
  return (
    <Sheet label={t('qr.title')} onClose={onClose}>
      <Header title={t('qr.title')}>
        <IconButton icon="close" label={t('common.close')} onClick={onClose} />
      </Header>
      {!enabled && <Note icon="lock">{t('qr.off')}</Note>}
      {enabled && (
        <>
          <QrCode text={url} label={t('qr.image', { code: roomCode })} />
          <p className="full-code center">{formatCode(roomCode + code.pin)}</p>
          <div className="actions">
            <Button
              quiet={canShareLinks()}
              icon={copied ? 'check' : 'link'}
              onClick={() => {
                copy(url);
              }}
            >
              {t(copied ? 'room.linkCopied' : 'room.copyLink')}
            </Button>
            {canShareLinks() && (
              <Button icon="share" onClick={() => void share()}>
                {t('room.shareLink')}
              </Button>
            )}
          </div>
        </>
      )}
    </Sheet>
  );
}
