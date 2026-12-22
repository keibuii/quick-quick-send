import { useState } from 'react';

import { formatBytes } from '../../lib/format-bytes';
import { isIos } from '../../lib/device';
import { t } from '../../lib/i18n';
import { Button, IconButton } from '../../ui/controls';
import { FileTile } from '../../ui/FileTile';
import { Header, Message, Note, Spacer } from '../../ui/layout';
import { useRoomStore } from '../room/context';
import type { RoomState } from '../room/state';
import { announcedSoFar, checkSelection, type Selection } from './check-selection';
import { useFilePicker } from './use-file-picker';

/** Each preview decodes a full-size photo: phones run out of memory with hundreds. */
const MAX_PREVIEWS = 48;

interface PickScreenProps {
  room: RoomState;
  initial: File[];
  /** Somebody is there to receive. */
  canSend: boolean;
  onClose: () => void;
  onSent: () => void;
}

/** Looks over the chosen files before sending them. */
export function PickScreen({ room, initial, canSend, onClose, onSent }: PickScreenProps) {
  const store = useRoomStore();
  const { limits } = room;
  const check = (files: File[]): Selection =>
    limits === null
      ? { files, tooLarge: 0, tooMany: 0, overTotal: 0 }
      : checkSelection(files, limits, announcedSoFar(room));
  const [selection, setSelection] = useState(() => check(initial));
  const { files } = selection;
  const total = files.reduce((sum, file) => sum + file.size, 0);
  const { pick, chooser } = useFilePicker((more) => {
    setSelection(check([...files, ...more]));
  });
  return (
    <main className="screen">
      <Header
        title={t('common.files', { count: files.length })}
        back={{ label: t('common.back'), onClick: onClose }}
      >
        <IconButton icon="plus" label={t('room.addFiles')} onClick={pick} />
      </Header>
      {files.length > 0 ? (
        <p className="soft">{formatBytes(total)}</p>
      ) : (
        <Message icon="file" title={t('pick.empty')} />
      )}
      <LeftOut selection={selection} room={room} />
      <Previews
        files={files}
        onRemove={(removed) => {
          setSelection(check(files.filter((f) => f !== removed)));
        }}
      />
      <Spacer />
      {isIos(navigator) && <Note icon="image">{t('pick.hint')}</Note>}
      {!canSend && <Note icon="user">{t('pick.nobody')}</Note>}
      <div className="actions">
        <Button
          icon="send"
          disabled={!canSend || files.length === 0}
          onClick={() => {
            void store.send(files);
            onSent();
          }}
        >
          {t('pick.sendCount', { count: files.length })}
        </Button>
      </div>
      {chooser}
    </main>
  );
}

function LeftOut({ selection, room }: { selection: Selection; room: RoomState }) {
  const { tooLarge, tooMany, overTotal } = selection;
  const { limits } = room;
  if (limits === null || tooLarge + tooMany + overTotal === 0) {
    return null;
  }
  const maxFile = formatBytes(limits.max_file_size);
  const maxTotal = formatBytes(limits.max_room_upload);
  return (
    <Note icon="alert">
      {tooLarge > 0 && <p>{t('pick.tooLarge', { count: tooLarge, limit: maxFile })}</p>}
      {tooMany > 0 && (
        <p>{t('pick.tooMany', { count: tooMany, limit: limits.max_files_per_room })}</p>
      )}
      {overTotal > 0 && <p>{t('pick.overTotal', { count: overTotal, limit: maxTotal })}</p>}
    </Note>
  );
}

interface PreviewsProps {
  files: readonly File[];
  onRemove: (file: File) => void;
}

function Previews({ files, onRemove }: PreviewsProps) {
  const hidden = files.length - MAX_PREVIEWS;
  return (
    <>
      <ul className="tiles">
        {files.slice(0, MAX_PREVIEWS).map((file, index) => (
          <li key={`${String(index)}-${file.name}`}>
            <FileTile file={file} />
            <button
              type="button"
              className="tile-remove"
              aria-label={t('pick.remove', { name: file.name })}
              onClick={() => {
                onRemove(file);
              }}
            >
              ×
            </button>
          </li>
        ))}
      </ul>
      {hidden > 0 && <p className="soft">{t('pick.more', { count: hidden })}</p>}
    </>
  );
}
