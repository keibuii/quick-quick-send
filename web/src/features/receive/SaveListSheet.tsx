import { formatBytes } from '../../lib/format-bytes';
import { t } from '../../lib/i18n';
import { Button, IconButton } from '../../ui/controls';
import { FileTile } from '../../ui/FileTile';
import { Header, Sheet, Spacer } from '../../ui/layout';
import { useReceivedFile } from './use-received-file';
import { useSave, type SavableFile, type SaveTarget } from './use-save';

/** One file per tap: works in every browser, however many files there are. */
export function SaveListSheet({ onClose, ...target }: SaveTarget & { onClose: () => void }) {
  const { roomCode, files } = target;
  const actions = useSave(target);
  const done = files.filter((f) => f.saved === 'folder' || f.saved === 'handed_over').length;
  const busy = files.some((f) => f.saved === 'saving');
  return (
    <Sheet full label={t('receive.each')} onClose={onClose}>
      <Header title={t('receive.each')} back={{ label: t('common.back'), onClick: onClose }} />
      <ul>
        {files.map((file) => (
          <SaveRow
            key={file.info.fileId}
            roomCode={roomCode}
            file={file}
            onSave={() => void actions.handOver([file.info.fileId])}
          />
        ))}
      </ul>
      <Spacer />
      {actions.failed && <p role="alert">{t('receive.saveFailed')}</p>}
      <p className="soft small center">{t('receive.tappedCount', { done, total: files.length })}</p>
      {files.length > 1 && (
        <div className="stack">
          <Button icon="zip" quiet disabled={busy} onClick={() => void actions.zip()}>
            {t('receive.zip')}
          </Button>
        </div>
      )}
    </Sheet>
  );
}

interface SaveRowProps {
  roomCode: string;
  file: SavableFile;
  onSave: () => void;
}

function SaveRow({ roomCode, file: { info, saved }, onSave }: SaveRowProps) {
  const opened = useReceivedFile(roomCode, info.fileId);
  const tapped = saved === 'folder' || saved === 'handed_over';
  const label = t(tapped ? 'receive.saveOneAgain' : 'receive.saveOne', { name: info.name });
  return (
    <li className="row">
      <span className="thumbnail">{opened !== null && <FileTile file={opened} />}</span>
      <span className="grow">
        {info.name}
        <br />
        <span className="soft small">
          {formatBytes(info.size)}
          {tapped && `, ${t('receive.tapped')}`}
        </span>
      </span>
      <IconButton
        icon={tapped ? 'retry' : 'save'}
        label={label}
        primary={!tapped}
        disabled={saved === 'saving'}
        onClick={onSave}
      />
    </li>
  );
}
