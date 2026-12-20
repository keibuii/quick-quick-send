import { useState } from 'react';

import { isIos } from '../../lib/device';
import { t } from '../../lib/i18n';
import { Button } from '../../ui/controls';
import { useRoomStore } from '../room/context';
import { receivedFiles } from '../room/progress';
import type { RoomState } from '../room/state';
import { SaveListSheet } from './SaveListSheet';
import { needsFilesHint, ShareButtons } from './ShareButtons';
import { idsOf, useSave, type SavableFile, type SaveActions, type SaveTarget } from './use-save';
import { ZipButton } from './ZipButton';

/** Saves what has arrived in the open room so far. */
export function RoomSavePanel({ room }: { room: RoomState }) {
  const store = useRoomStore();
  return (
    <SavePanel
      roomCode={room.roomCode}
      files={receivedFiles(room)}
      onSaved={(ids) => {
        void store.markSaved(room.roomCode, ids);
      }}
    />
  );
}

/**
 * Gets received files out of the app: one by one, or all together through the
 * share sheet on iPhones and as a .zip elsewhere. Nothing to show before the
 * first file.
 */
export function SavePanel(target: SaveTarget) {
  const { files } = target;
  const actions = useSave(target);
  const [listed, setListed] = useState(false);
  if (files.length === 0) {
    return null;
  }
  return (
    <div className="stack">
      {actions.failed ? <SaveFailure files={files} /> : <SaveSummary files={files} />}
      {files.length === 1 ? (
        <OnlyFileButton files={files} actions={actions} />
      ) : (
        <SeveralFilesButtons
          files={files}
          actions={actions}
          onList={() => {
            actions.clearFailure();
            setListed(true);
          }}
        />
      )}
      {listed && (
        <SaveListSheet
          {...target}
          onClose={() => {
            setListed(false);
          }}
        />
      )}
    </div>
  );
}

function SaveFailure({ files }: Pick<SaveTarget, 'files'>) {
  if (files.length === 1 || !isIos(navigator)) {
    return (
      <p role="alert" className="center">
        {t('receive.saveFailed')}
      </p>
    );
  }
  return (
    <div role="alert" className="center">
      <b>{t('receive.shareFailed')}</b>
      <p className="soft">{t('receive.shareFailedHint')}</p>
    </div>
  );
}

/** Never claims "saved": the app cannot know. */
function SaveSummary({ files }: Pick<SaveTarget, 'files'>) {
  const unsaved = files.filter((f) => !f.saved).length;
  const shared = isIos(navigator);
  if (unsaved > 0) {
    const all = unsaved === files.length;
    return (
      <div className="center">
        <b>{all ? t('receive.unsaved') : t('receive.someUnsaved', { count: unsaved })}</b>
        {shared && files.length > 1 && needsFilesHint(files) && (
          <p className="soft">{t('receive.toFilesHint')}</p>
        )}
      </div>
    );
  }
  return (
    <div className="center">
      <b>{shared ? t('receive.shared', { count: files.length }) : t('receive.handedOver')}</b>
      <p className="soft">{t(shared ? 'receive.sharedHint' : 'receive.handedOverHint')}</p>
    </div>
  );
}

interface SaveButtonsProps {
  files: readonly SavableFile[];
  actions: SaveActions;
}

function OnlyFileButton({ files, actions }: SaveButtonsProps) {
  const saved = files.every((f) => f.saved);
  return (
    <Button
      icon={saved ? 'retry' : 'save'}
      quiet={saved}
      onClick={() => void actions.save(idsOf(files))}
    >
      {saved ? t('receive.saveAgain') : t('receive.save', { count: files.length })}
    </Button>
  );
}

function SeveralFilesButtons({
  files,
  actions,
  onList,
}: SaveButtonsProps & { onList: () => void }) {
  if (isIos(navigator)) {
    return <ShareButtons files={files} actions={actions} onList={onList} />;
  }
  const saved = files.every((f) => f.saved);
  return (
    <>
      <Button icon="file" quiet={saved} onClick={onList}>
        {t('receive.each')}
      </Button>
      <ZipButton again={saved} actions={actions} />
    </>
  );
}
