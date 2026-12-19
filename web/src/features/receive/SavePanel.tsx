import { useState } from 'react';

import type { FileId } from '../../core/protocol';
import { t } from '../../lib/i18n';
import { Button } from '../../ui/controls';
import { Icon } from '../../ui/Icon';
import { useRoomStore } from '../room/context';
import { receivedFiles } from '../room/progress';
import type { RoomState } from '../room/state';
import { useSaveFolder } from './folder-context';
import { FolderSheet } from './FolderSheet';
import { SaveListSheet } from './SaveListSheet';
import { isMedia } from './media';
import {
  useAutoSave,
  useSave,
  type SavableFile,
  type SaveActions,
  type SaveTarget,
} from './use-save';

/** Saves what has arrived in the open room so far. */
export function RoomSavePanel({ room }: { room: RoomState }) {
  const store = useRoomStore();
  return (
    <SavePanel
      auto
      roomCode={room.roomCode}
      files={receivedFiles(room)}
      onStatus={(ids, status) => {
        store.markSaved(ids, status);
      }}
    />
  );
}

/**
 * Gets received files out of the app in the way this browser can do best;
 * nothing to show before the first file.
 */
export function SavePanel({ auto, ...target }: SaveTarget & { auto?: boolean }) {
  const { files } = target;
  const actions = useSave(target);
  const [sheet, setSheet] = useState<'folder' | 'list' | null>(null);
  useAutoSave(auto === true && sheet === null, files, actions);
  if (files.length === 0) {
    return null;
  }
  const saving = files.some((f) => f.saved === 'saving');
  const openList = () => {
    setSheet('list');
  };
  const close = () => {
    setSheet(null);
  };
  return (
    <div className="stack">
      {!saving && <SaveSummary files={files} actions={actions} />}
      {actions.failed && <p role="alert">{t('receive.saveFailed')}</p>}
      {saving ? (
        <>
          <Button icon="save" disabled>
            {t('receive.saving')}
          </Button>
          {/* A way out if the browser never finishes writing. */}
          <ListButton onList={openList} />
        </>
      ) : (
        <SaveButtons
          files={files}
          actions={actions}
          onList={openList}
          onFolder={() => {
            setSheet('folder');
          }}
        />
      )}
      {sheet === 'list' && <SaveListSheet {...target} onClose={close} />}
      {sheet === 'folder' && (
        <FolderSheet
          onClose={close}
          onPicked={() => {
            close();
            void actions.writeAll(files.map((f) => f.info.fileId));
          }}
          onZip={() => {
            close();
            void actions.zip();
          }}
          onList={openList}
        />
      )}
    </div>
  );
}

interface SaveSummaryProps {
  files: readonly SavableFile[];
  actions: SaveActions;
}

/** Claims "saved" only for what the app wrote itself. */
function SaveSummary({ files, actions: { way } }: SaveSummaryProps) {
  const { folder } = useSaveFolder();
  const unsaved = files.filter((f) => f.saved === 'unsaved');
  if (unsaved.length > 0) {
    const title =
      unsaved.length === files.length
        ? t('receive.unsaved')
        : t('receive.someUnsaved', { count: unsaved.length });
    const onlyOthers = way === 'share' && !unsaved.some((f) => isMedia(f.info));
    return <Summary title={title} hint={onlyOthers ? t('receive.othersHint') : null} />;
  }
  if (files.every((f) => f.saved === 'folder')) {
    return (
      <div className="center">
        <b>{t('receive.saved', { count: files.length })}</b>
        {folder !== null && (
          <p className="soft">
            <Icon name="folder" /> {folder.name}
          </p>
        )}
      </div>
    );
  }
  return way === 'share' ? (
    <Summary title={t('receive.shared', { count: files.length })} hint={t('receive.sharedHint')} />
  ) : (
    <Summary title={t('receive.handedOver')} hint={t('receive.handedOverHint')} />
  );
}

function Summary({ title, hint }: { title: string; hint: string | null }) {
  return (
    <div className="center">
      <b>{title}</b>
      {hint !== null && <p className="soft">{hint}</p>}
    </div>
  );
}

interface SaveButtonsProps {
  files: readonly SavableFile[];
  actions: SaveActions;
  onList: () => void;
  onFolder: () => void;
}

function SaveButtons(props: SaveButtonsProps) {
  const { files, actions, onFolder } = props;
  const { folder } = useSaveFolder();
  const unsaved = idsOf(files.filter((f) => f.saved === 'unsaved'));
  if (actions.way === 'share') {
    return <ShareButtons {...props} />;
  }
  const all = idsOf(files);
  const due = unsaved.length > 0 ? unsaved : all;
  const done = unsaved.length === 0;
  if (actions.way === 'browser' && files.length > 1) {
    return <BrowserButtons {...props} done={done} />;
  }
  const save = () => {
    if (folder !== null) {
      void actions.toFolder(due);
    } else if (files.length === 1) {
      void actions.handOver(due);
    } else {
      onFolder();
    }
  };
  return (
    <>
      <Button icon={done ? 'retry' : 'save'} quiet={done} onClick={save}>
        {done ? t('receive.saveAgain') : t('receive.save', { count: due.length })}
      </Button>
      {actions.failed && files.length > 1 && <ListButton {...props} />}
    </>
  );
}

function ListButton({ onList }: Pick<SaveButtonsProps, 'onList'>) {
  return (
    <Button icon="file" quiet onClick={onList}>
      {t('receive.each')}
    </Button>
  );
}

function BrowserButtons({ actions, onList, done }: SaveButtonsProps & { done: boolean }) {
  return (
    <>
      <Button icon="file" quiet={done} onClick={onList}>
        {t('receive.each')}
      </Button>
      <Button icon="zip" quiet onClick={() => void actions.zip()}>
        {t(done ? 'receive.zipAgain' : 'receive.zip')}
      </Button>
    </>
  );
}

const MIXED = {
  media: { icon: 'image', save: 'receive.saveMedia', again: 'receive.saveMediaAgain' },
  others: { icon: 'file', save: 'receive.saveOthers', again: 'receive.saveOthersAgain' },
} as const;
const ONE_KIND = { icon: 'save', save: 'receive.save', again: 'receive.saveAgain' } as const;

/**
 * The share sheet saves photos and silently leaves out other files, so each
 * kind gets its own button.
 */
function ShareButtons({ files, actions, onList }: SaveButtonsProps) {
  const media = files.filter((f) => isMedia(f.info));
  const others = files.filter((f) => !isMedia(f.info));
  const mixed = media.length > 0 && others.length > 0;
  const groups = mixed
    ? [
        { ...MIXED.media, files: media },
        { ...MIXED.others, files: others },
      ]
    : [{ ...ONE_KIND, files }];
  // What is still to be saved comes first.
  const isDone = (group: { files: readonly SavableFile[] }) =>
    !group.files.some((f) => f.saved === 'unsaved');
  return (
    <>
      {groups
        .toSorted((a, b) => Number(isDone(a)) - Number(isDone(b)))
        .map((group) => {
          const unsaved = group.files.filter((f) => f.saved === 'unsaved');
          const done = isDone(group);
          return (
            <Button
              key={group.save}
              icon={done ? 'retry' : group.icon}
              quiet={done}
              onClick={() => void actions.handOver(idsOf(done ? group.files : unsaved))}
            >
              {done ? t(group.again) : t(group.save, { count: unsaved.length })}
            </Button>
          );
        })}
      {actions.failed && files.length > 1 && <ListButton onList={onList} />}
    </>
  );
}

function idsOf(files: readonly SavableFile[]): FileId[] {
  return files.map((f) => f.info.fileId);
}
