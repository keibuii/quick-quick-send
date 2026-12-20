import { useCallback, useEffect, useState } from 'react';

import type { FileId } from '../../core/protocol';
import { formatBytes } from '../../lib/format-bytes';
import { t } from '../../lib/i18n';
import { Button, IconButton } from '../../ui/controls';
import { Icon } from '../../ui/Icon';
import { Header, Message, Sheet, Spacer } from '../../ui/layout';
import { useRoomStore } from '../room/context';
import { SavePanel } from './SavePanel';
import { idsOf, type SavableFile } from './use-save';

interface RoomFiles {
  roomCode: string;
  files: SavableFile[];
}

function sizeOf(rooms: readonly RoomFiles[]): number {
  return rooms.flatMap((r) => r.files).reduce((total, { info }) => total + info.size, 0);
}

function useReceivedRooms() {
  const store = useRoomStore();
  const [rooms, setRooms] = useState<RoomFiles[] | null>(null);
  const load = useCallback(async () => {
    const byRoom = new Map<string, SavableFile[]>();
    for (const { roomCode, file: info, saved } of await store.receivedFiles()) {
      byRoom.set(roomCode, [...(byRoom.get(roomCode) ?? []), { info, saved }]);
    }
    return [...byRoom].map(([roomCode, files]) => ({ roomCode, files }));
  }, [store]);
  useEffect(() => {
    void load().then(setRooms);
  }, [load]);
  const remove = async (doomed: readonly RoomFiles[]) => {
    for (const { roomCode, files } of doomed) {
      await store.deleteReceived(roomCode, idsOf(files));
    }
    setRooms(await load());
  };
  const markSaved = async (roomCode: string, fileIds: readonly FileId[]) => {
    await store.markSaved(roomCode, fileIds);
    setRooms(await load());
  };
  return { rooms, remove, markSaved };
}

interface ReceivedFilesScreenProps {
  onBack: () => void;
  /** The room whose files to open right away. */
  showing?: string | null;
}

/** Files that arrived in any room and have not been deleted from the app. */
export function ReceivedFilesScreen({ onBack, showing = null }: ReceivedFilesScreenProps) {
  const { rooms, remove, markSaved } = useReceivedRooms();
  const [doomed, setDoomed] = useState<RoomFiles[] | null>(null);
  const [saving, setSaving] = useState(showing);
  const savingRoom = rooms?.find((r) => r.roomCode === saving);
  return (
    <main className="screen">
      <Header
        title={t('settings.receivedFiles')}
        back={{ label: t('common.back'), onClick: onBack }}
      />
      {rooms?.length === 0 && (
        <Message icon="file" title={t('received.empty')}>
          {t('received.emptyHint')}
        </Message>
      )}
      <ul>
        {rooms?.map((room) => (
          <RoomRow
            key={room.roomCode}
            room={room}
            onSave={() => {
              setSaving(room.roomCode);
            }}
            onDelete={() => {
              setDoomed([room]);
            }}
          />
        ))}
      </ul>
      <Spacer />
      {rooms !== null && rooms.length > 0 && (
        <div className="stack">
          <p className="soft small center">{t('received.expiry')}</p>
          <Button
            quiet
            icon="trash"
            onClick={() => {
              setDoomed(rooms);
            }}
          >
            {t('received.deleteAll', { size: formatBytes(sizeOf(rooms)) })}
          </Button>
        </div>
      )}
      {savingRoom !== undefined && (
        <SaveSheet
          room={savingRoom}
          onSaved={(ids) => void markSaved(savingRoom.roomCode, ids)}
          onClose={() => {
            setSaving(null);
          }}
        />
      )}
      {doomed !== null && (
        <ConfirmDelete
          count={doomed.flatMap((r) => r.files).length}
          onClose={() => {
            setDoomed(null);
          }}
          onConfirm={() => void remove(doomed)}
        />
      )}
    </main>
  );
}

interface SaveSheetProps {
  room: RoomFiles;
  onSaved: (fileIds: readonly FileId[]) => void;
  onClose: () => void;
}

function SaveSheet({ room, onSaved, onClose }: SaveSheetProps) {
  const title = t('room.title', { code: room.roomCode });
  return (
    <Sheet label={title} onClose={onClose}>
      <Header title={title}>
        <IconButton icon="close" label={t('common.close')} onClick={onClose} />
      </Header>
      <SavePanel roomCode={room.roomCode} files={room.files} onSaved={onSaved} />
    </Sheet>
  );
}

interface RoomRowProps {
  room: RoomFiles;
  onSave: () => void;
  onDelete: () => void;
}

function RoomRow({ room, onSave, onDelete }: RoomRowProps) {
  const { roomCode: code, files } = room;
  const size = formatBytes(sizeOf([room]));
  return (
    <li className="row">
      <Icon name="file" />
      <span className="grow">
        {t('room.title', { code })}
        <br />
        <span className="soft small">{t('received.summary', { count: files.length, size })}</span>
      </span>
      <IconButton icon="save" label={t('received.save', { code })} onClick={onSave} />
      <IconButton icon="trash" label={t('received.delete', { code })} onClick={onDelete} />
    </li>
  );
}

interface ConfirmDeleteProps {
  count: number;
  onClose: () => void;
  onConfirm: () => void;
}

function ConfirmDelete({ count, onClose, onConfirm }: ConfirmDeleteProps) {
  const title = t('received.confirmTitle', { count });
  return (
    <Sheet label={title} onClose={onClose}>
      <h2>{title}</h2>
      <p className="soft">{t('received.confirmText')}</p>
      <div className="stack">
        <Button onClick={onClose}>{t('received.confirmNo')}</Button>
        <Button
          quiet
          icon="trash"
          onClick={() => {
            onConfirm();
            onClose();
          }}
        >
          {t('received.confirmYes')}
        </Button>
      </div>
    </Sheet>
  );
}
