import { t } from '../../lib/i18n';
import { IconButton } from '../../ui/controls';
import { percent, type Progress } from './progress';

interface TransferLineProps {
  label: string;
  progress: Progress;
  /** Offers to stop the transfer. */
  onStop?: (() => void) | undefined;
}

/** A second transfer next to the main one, such as files sent back to the host. */
export function TransferLine({ label, progress, onStop }: TransferLineProps) {
  const value = percent(progress);
  return (
    <div className="transfer-line">
      <div className="facts">
        <span>{label}</span>
        <span aria-label={t('room.fileCount')}>
          {progress.filesDone}/{progress.files}
        </span>
        {onStop !== undefined && (
          <IconButton icon="close" label={t('stop.title')} onClick={onStop} />
        )}
      </div>
      <progress max={100} value={value} aria-label={label} />
    </div>
  );
}
