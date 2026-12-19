import { useState } from 'react';

import { isIos } from '../../lib/device';
import { t } from '../../lib/i18n';
import { Button } from '../../ui/controls';
import { useRoomStore } from '../room/context';
import { receivedFiles } from '../room/progress';
import type { RoomState } from '../room/state';
import { isMedia } from './media';
import { SaveListSheet } from './SaveListSheet';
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
        store.markSaved(ids);
      }}
    />
  );
}

/**
 * Gets received files out of the app, the same way on every device: one by
 * one or as a .zip. Nothing to show before the first file.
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
      <SaveSummary files={files} />
      {actions.failed && <p role="alert">{t('receive.saveFailed')}</p>}
      {files.length === 1 ? (
        <OnlyFileButton files={files} actions={actions} />
      ) : (
        <SeveralFilesButtons
          files={files}
          actions={actions}
          onList={() => {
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

/** Never claims "saved": the app cannot know. */
function SaveSummary({ files }: Pick<SaveTarget, 'files'>) {
  const unsaved = files.filter((f) => !f.saved).length;
  if (unsaved > 0) {
    const all = unsaved === files.length;
    return (
      <p className="center">
        <b>{all ? t('receive.unsaved') : t('receive.someUnsaved', { count: unsaved })}</b>
      </p>
    );
  }
  const shared = isIos(navigator);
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
  const media = isIos(navigator) ? files.filter((f) => isMedia(f.info)) : [];
  const mediaButton = media.length > 1 && <MediaButton files={media} actions={actions} />;
  const mediaFirst = media.length > 1 && media.some((f) => !f.saved);
  return (
    <>
      {mediaFirst && mediaButton}
      <Button icon="file" quiet={mediaFirst || files.every((f) => f.saved)} onClick={onList}>
        {t('receive.each')}
      </Button>
      <ZipButton again={files.every((f) => f.saved)} actions={actions} />
      {!mediaFirst && mediaButton}
    </>
  );
}

/** iPhone only: the share sheet puts them all into the photo library at once. */
function MediaButton({ files, actions }: SaveButtonsProps) {
  const unsaved = files.filter((f) => !f.saved);
  const again = unsaved.length === 0;
  return (
    <Button
      icon={again ? 'retry' : 'image'}
      quiet={again}
      onClick={() => void actions.save(idsOf(again ? files : unsaved))}
    >
      {again ? t('receive.saveMediaAgain') : t('receive.saveMedia', { count: unsaved.length })}
    </Button>
  );
}
