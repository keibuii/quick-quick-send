import { useCallback, useEffect, useState } from 'react';

import type { FileId } from '../../core/protocol';
import type { FileInfo } from '../../core/session';
import { formatBytes } from '../../lib/format-bytes';
import { t } from '../../lib/i18n';
import { Button, IconButton } from '../../ui/controls';
import { Icon } from '../../ui/Icon';
import { Header, Message, Sheet, Spacer } from '../../ui/layout';
import { useRoomStore } from '../room/context';
import type { SaveStatus } from '../room/state';
import { SavePanel } from './SavePanel';

interface RoomFiles {
  roomCode: string;
  files: FileInfo[];
}

function sizeOf(rooms: readonly RoomFiles[]): number {
  return rooms.flatMap((r) => r.files).reduce((total, file) => total + file.size, 0);
}

function useReceivedRooms() {
  const store = useRoomStore();
  const [rooms, setRooms] = useState<RoomFiles[] | null>(null);
  const load = useCallback(async () => {
    const byRoom = new Map<string, FileInfo[]>();
    for (const { roomCode, file } of await store.receivedFiles()) {
      byRoom.set(roomCode, [...(byRoom.get(roomCode) ?? []), file]);
    }
    return [...byRoom].map(([roomCode, files]) => ({ roomCode, files }));
  }, [store]);
  useEffect(() => {
    void load().then(setRooms);
  }, [load]);
  const remove = async (doomed: readonly RoomFiles[]) => {
    for (const { roomCode, files } of doomed) {
      const ids = files.map((f) => f.fileId);
      await store.deleteReceived(roomCode, ids);
    }
    setRooms(await load());
  };
  return { rooms, remove };
}

/** Files that arrived in any room and have not been deleted from the app. */
export function ReceivedFilesScreen({ onBack }: { onBack: () => void }) {
  const { rooms, remove } = useReceivedRooms();
  const [doomed, setDoomed] = useState<RoomFiles[] | null>(null);
  const [saving, setSaving] = useState<RoomFiles | null>(null);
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
              setSaving(room);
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
      {saving !== null && (
        <SaveSheet
          room={saving}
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

function SaveSheet({ room, onClose }: { room: RoomFiles; onClose: () => void }) {
  const [saved, setSaved] = useState<ReadonlyMap<FileId, SaveStatus>>(new Map());
  const title = t('room.title', { code: room.roomCode });
  return (
    <Sheet label={title} onClose={onClose}>
      <Header title={title}>
        <IconButton icon="close" label={t('common.close')} onClick={onClose} />
      </Header>
      <SavePanel
        roomCode={room.roomCode}
        files={room.files.map((info) => ({ info, saved: saved.get(info.fileId) ?? 'unsaved' }))}
        onStatus={(ids, status) => {
          setSaved((before) => new Map([...before, ...ids.map((id) => [id, status] as const)]));
        }}
      />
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
