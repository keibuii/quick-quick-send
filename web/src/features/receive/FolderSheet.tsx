import { t } from '../../lib/i18n';
import { Button, IconButton } from '../../ui/controls';
import { Header, Sheet } from '../../ui/layout';
import { useSaveFolder } from './folder-context';

interface FolderSheetProps {
  onClose: () => void;
  onPicked: () => void;
  onZip: () => void;
  onList: () => void;
}

/** The first time: one folder for everything, or the ways other browsers have. */
export function FolderSheet({ onClose, onPicked, onZip, onList }: FolderSheetProps) {
  const { store } = useSaveFolder();
  const pick = async () => {
    if (await store.pick()) {
      onPicked();
    }
  };
  return (
    <Sheet label={t('receive.where')} onClose={onClose}>
      <Header title={t('receive.where')}>
        <IconButton icon="close" label={t('common.close')} onClick={onClose} />
      </Header>
      <p>{t('receive.whereText')}</p>
      <div className="stack">
        <Button icon="folder" onClick={() => void pick()}>
          {t('receive.pickFolder')}
        </Button>
        <Button icon="zip" quiet onClick={onZip}>
          {t('receive.zip')}
        </Button>
        <Button icon="file" quiet onClick={onList}>
          {t('receive.each')}
        </Button>
      </div>
    </Sheet>
  );
}
