import { t } from '../../lib/i18n';
import { percent, type Progress } from './progress';

/** A second transfer next to the main one, such as files sent back to the host. */
export function TransferLine({ label, progress }: { label: string; progress: Progress }) {
  const value = percent(progress);
  return (
    <div className="transfer-line">
      <div className="facts">
        <span>{label}</span>
        <span aria-label={t('room.fileCount')}>
          {progress.filesDone}/{progress.files}
        </span>
      </div>
      <progress max={100} value={value} aria-label={label} />
    </div>
  );
}
