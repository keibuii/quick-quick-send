import { useState, type ReactNode } from 'react';

import { isAndroid } from '../../lib/device';
import { t } from '../../lib/i18n';
import { Button } from '../../ui/controls';
import { Sheet } from '../../ui/layout';
import { pickFiles, type Accept } from './pick-files';

interface FilePicker {
  pick: () => void;
  /** Render it on the screen that calls `pick`. */
  chooser: ReactNode;
}

/**
 * Android offers the gallery only to pages that ask for photos, so there the
 * user says first what to choose. Elsewhere the system's chooser opens at once
 * and unfiltered: with a filter, iPhones hide the Files app, the only way to
 * the untouched HEIC photo (docs/design/06-web-client.md, platform notes).
 */
export function useFilePicker(onPicked: (files: File[]) => void): FilePicker {
  const [choosing, setChoosing] = useState(false);
  const pick = () => {
    if (isAndroid(navigator)) {
      setChoosing(true);
    } else {
      pickFiles(onPicked);
    }
  };
  const choose = (accept: Accept) => {
    setChoosing(false);
    pickFiles(onPicked, accept);
  };
  const chooser = choosing && (
    <Sheet
      label={t('pick.what')}
      onClose={() => {
        setChoosing(false);
      }}
    >
      <h2>{t('pick.what')}</h2>
      <div className="stack">
        <Button
          icon="image"
          onClick={() => {
            choose('image/*,video/*');
          }}
        >
          {t('pick.media')}
        </Button>
        <Button
          quiet
          icon="file"
          onClick={() => {
            choose('');
          }}
        >
          {t('pick.anyFile')}
        </Button>
      </div>
    </Sheet>
  );
  return { pick, chooser };
}
