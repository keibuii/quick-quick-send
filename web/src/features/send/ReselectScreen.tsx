import { useState } from 'react';

import { t } from '../../lib/i18n';
import { Button } from '../../ui/controls';
import { Icon } from '../../ui/Icon';
import { Header, Note, Spacer } from '../../ui/layout';
import { useRoomStore } from '../room/context';
import { filesWithoutSource } from '../room/progress';
import type { RoomState } from '../room/state';
import { useFilePicker } from './use-file-picker';

/** After a reload the browser no longer lets the app read the files being sent. */
export function ReselectScreen({ room }: { room: RoomState }) {
  const store = useRoomStore();
  const [mismatch, setMismatch] = useState(false);
  const missing = filesWithoutSource(room).map((f) => f.info);
  const ids = missing.map((info) => info.fileId);
  const { pick, chooser } = useFilePicker((files) => {
    void store.reattach(ids, files).then((unmatched) => {
      setMismatch(unmatched > 0);
    });
  });
  return (
    <main className="screen">
      <Header title={t('reselect.title', { count: missing.length })} />
      <p className="soft">{t('reselect.text')}</p>
      <ul>
        {missing.map((info) => (
          <li key={info.fileId} className="row">
            <Icon name="file" />
            <span className="grow">{info.name}</span>
          </li>
        ))}
      </ul>
      <Spacer />
      {mismatch && <Note icon="alert">{t('reselect.mismatch')}</Note>}
      <div className="stack">
        <Button icon="file" onClick={pick}>
          {t('reselect.pick')}
        </Button>
        <Button quiet icon="trash" onClick={() => void store.dropFiles(ids)}>
          {t('reselect.drop')}
        </Button>
      </div>
      {chooser}
    </main>
  );
}
