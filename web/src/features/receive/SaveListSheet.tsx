import { isIos } from '../../lib/device';
import { formatBytes } from '../../lib/format-bytes';
import { t } from '../../lib/i18n';
import { IconButton } from '../../ui/controls';
import { FileTile } from '../../ui/FileTile';
import { Header, Sheet, Spacer } from '../../ui/layout';
import { useReceivedFile } from './use-received-file';
import { useSave, type SavableFile, type SaveTarget } from './use-save';
import { ZipButton } from './ZipButton';

/** One file per tap: works in every browser, however many files there are. */
export function SaveListSheet({ onClose, ...target }: SaveTarget & { onClose: () => void }) {
  const { roomCode, files } = target;
  const actions = useSave(target);
  const done = files.filter((f) => f.saved).length;
  return (
    <Sheet full label={t('receive.each')} onClose={onClose}>
      <Header title={t('receive.each')} back={{ label: t('common.back'), onClick: onClose }} />
      <ul>
        {files.map((file) => (
          <SaveRow
            key={file.info.fileId}
            roomCode={roomCode}
            file={file}
            onSave={() => void actions.save([file.info.fileId])}
          />
        ))}
      </ul>
      <Spacer />
      {actions.failed && <p role="alert">{t('receive.saveFailed')}</p>}
      <p className="soft small center">{t('receive.tappedCount', { done, total: files.length })}</p>
      {files.length > 1 && !isIos(navigator) && (
        <div className="stack">
          <ZipButton again={done === files.length} actions={actions} />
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
  const label = t(saved ? 'receive.saveOneAgain' : 'receive.saveOne', { name: info.name });
  return (
    <li className="row">
      <span className="thumbnail">{opened !== null && <FileTile file={opened} />}</span>
      <span className="grow">
        {info.name}
        <br />
        <span className="soft small">
          {formatBytes(info.size)}
          {saved && `, ${t('receive.tapped')}`}
        </span>
      </span>
      <IconButton icon={saved ? 'retry' : 'save'} label={label} primary={!saved} onClick={onSave} />
    </li>
  );
}
