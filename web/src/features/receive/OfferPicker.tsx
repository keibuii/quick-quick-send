import { useEffect, useState } from 'react';

import type { FileId } from '../../core/protocol';
import type { FileInfo } from '../../core/session';
import { isExecutable } from '../../lib/executable';
import { formatBytes } from '../../lib/format-bytes';
import { t } from '../../lib/i18n';
import { Button, IconButton } from '../../ui/controls';
import { Icon, type IconName } from '../../ui/Icon';
import { Fact, Note } from '../../ui/layout';
import { useRoomStore } from '../room/context';
import type { IncomingFile } from '../room/state';
import './receive.css';

function fileIcon({ mime }: FileInfo): IconName {
  if (mime.startsWith('image/')) {
    return 'image';
  }
  return mime.startsWith('video/') ? 'video' : 'file';
}

/** Space left for this app; `null` if the browser does not say. */
function useFreeSpace(): number | null {
  const [free, setFree] = useState<number | null>(null);
  useEffect(() => {
    navigator.storage.estimate().then(
      ({ quota, usage }) => {
        setFree(quota === undefined || usage === undefined ? null : quota - usage);
      },
      () => {
        setFree(null);
      },
    );
  }, []);
  return free;
}

/** Choose which of the offered files to receive; all are ticked to begin with. */
export function OfferPicker({ offers }: { offers: readonly IncomingFile[] }) {
  const store = useRoomStore();
  const free = useFreeSpace();
  // Remembers what was unticked: files offered meanwhile come in ticked.
  const [declined, setDeclined] = useState<ReadonlySet<FileId>>(new Set());
  const ids = offers.map((f) => f.info.fileId);
  const chosen = offers.filter((f) => !declined.has(f.info.fileId));
  const size = chosen.reduce((sum, f) => sum + f.info.size, 0);
  const programs = chosen.filter((f) => isExecutable(f.info.name));
  const fits = free === null || size <= free;
  const toggle = (fileId: FileId) => {
    const next = new Set(declined);
    if (!next.delete(fileId)) {
      next.add(fileId);
    }
    setDeclined(next);
  };
  return (
    <>
      <ul className="offers">
        {offers.map(({ info }) => (
          <OfferRow
            key={info.fileId}
            info={info}
            checked={!declined.has(info.fileId)}
            onToggle={() => {
              toggle(info.fileId);
            }}
          />
        ))}
      </ul>
      {programs.length > 0 && (
        <Note icon="alert">
          {t('offer.executable', { names: programs.map((f) => f.info.name).join(', ') })}
        </Note>
      )}
      {!fits && (
        <Note icon="disk">
          {t('offer.noSpace', { need: formatBytes(size), free: formatBytes(free) })}
        </Note>
      )}
      <div className="facts soft">
        <span>{t('offer.chosen', { count: chosen.length })}</span>
        {free !== null && (
          <Fact icon="disk" label={t('room.size')}>
            {t('offer.free', { size: formatBytes(free) })}
          </Fact>
        )}
      </div>
      <div className="actions">
        <IconButton
          icon="close"
          label={t('offer.decline')}
          onClick={() => void store.answerOffers(ids, new Set())}
        />
        <Button
          icon="down"
          disabled={chosen.length === 0 || !fits}
          onClick={() => void store.answerOffers(ids, new Set(chosen.map((f) => f.info.fileId)))}
        >
          {t('offer.accept', { size: formatBytes(size) })}
        </Button>
      </div>
    </>
  );
}

interface OfferRowProps {
  info: FileInfo;
  checked: boolean;
  onToggle: () => void;
}

function OfferRow({ info, checked, onToggle }: OfferRowProps) {
  return (
    <li>
      <label className="row choice">
        <Icon name={fileIcon(info)} />
        <span className="grow">
          {info.name}
          <br />
          <span className="soft small">{formatBytes(info.size)}</span>
        </span>
        <input
          type="checkbox"
          aria-label={t('offer.take', { name: info.name })}
          checked={checked}
          onChange={onToggle}
        />
        <span className="tick">
          <Icon name="check" />
        </span>
      </label>
    </li>
  );
}
