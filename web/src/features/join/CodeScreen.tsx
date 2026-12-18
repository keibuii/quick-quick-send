import { useState } from 'react';

import { t } from '../../lib/i18n';
import { Button } from '../../ui/controls';
import { Header, Note, Spacer } from '../../ui/layout';
import { formatCode, parseCode, type RoomTarget } from '../room/invite-url';
import './join.css';

interface CodeScreenProps {
  cameraBlocked: boolean;
  onBack: () => void;
  onEntered: (target: RoomTarget) => void;
}

export function CodeScreen({ cameraBlocked, onBack, onEntered }: CodeScreenProps) {
  const [code, setCode] = useState('');
  const target = parseCode(code);
  return (
    <main className="screen">
      <Header title={t('code.title')} back={{ label: t('common.back'), onClick: onBack }} />
      {cameraBlocked && <Note icon="alert">{t('code.cameraBlocked')}</Note>}
      <form
        className="form"
        onSubmit={(event) => {
          event.preventDefault();
          if (target !== null) {
            onEntered(target);
          }
        }}
      >
        <input
          className="code-input"
          value={code}
          aria-label={t('code.label')}
          aria-describedby="code-hint"
          inputMode="numeric"
          autoComplete="off"
          placeholder="0000-000000"
          onChange={(event) => {
            setCode(formatCode(event.target.value));
          }}
        />
        <p id="code-hint" className="soft center">
          {t('code.hint')}
        </p>
        <Spacer />
        <div className="actions">
          <Button submit icon="check" disabled={target === null}>
            {t('common.continue')}
          </Button>
        </div>
      </form>
    </main>
  );
}
