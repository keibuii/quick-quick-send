import { useState } from 'react';

import { LOCALES, t, type Locale, type MessageKey } from '../../lib/i18n';
import { cleanDeviceName, DEVICE_NAME_MAX } from '../../lib/settings';
import { Button, LinkRow, SwitchRow, TextField } from '../../ui/controls';
import { Icon } from '../../ui/Icon';
import { Header, Spacer } from '../../ui/layout';
import { useSaveFolder } from '../receive/folder-context';
import { useSettings } from './context';

export type SettingsPage = 'deviceName' | 'language' | 'receivedFiles' | 'help';

interface PageProps {
  onBack: () => void;
}

export function backButton(onBack: () => void) {
  return { label: t('common.back'), onClick: onBack };
}

export function SettingsScreen({
  onBack,
  onOpen,
}: PageProps & { onOpen: (page: SettingsPage) => void }) {
  const { store, settings, defaultName } = useSettings();
  const open = (page: SettingsPage) => () => {
    onOpen(page);
  };
  const name = settings.deviceName || defaultName;
  return (
    <main className="screen">
      <Header title={t('settings.title')} back={backButton(onBack)} />
      <div>
        <LinkRow
          icon="phone"
          label={t('settings.deviceName')}
          value={name}
          onClick={open('deviceName')}
        />
        <LinkRow
          icon="globe"
          label={t('settings.language')}
          value={LOCALES[settings.locale]}
          onClick={open('language')}
        />
        <SaveFolderRow />
        <LinkRow icon="disk" label={t('settings.receivedFiles')} onClick={open('receivedFiles')} />
        <SwitchRow
          icon="sun"
          label={t('settings.keepAwake')}
          checked={settings.keepAwake}
          onChange={(keepAwake) => {
            store.update({ keepAwake });
          }}
        />
        <LinkRow icon="help" label={t('settings.help')} onClick={open('help')} />
      </div>
    </main>
  );
}

/** Only where the browser can write to a folder. */
function SaveFolderRow() {
  const { store, folder } = useSaveFolder();
  return store.supported ? (
    <LinkRow
      icon="folder"
      label={t('settings.saveFolder')}
      value={folder?.name ?? t('settings.noSaveFolder')}
      onClick={() => void store.pick()}
    />
  ) : null;
}

export function DeviceNameScreen({ onBack }: PageProps) {
  const { store, settings, defaultName } = useSettings();
  const [name, setName] = useState(settings.deviceName);
  return (
    <main className="screen">
      <Header title={t('settings.deviceName')} back={backButton(onBack)} />
      <form
        className="form"
        onSubmit={(event) => {
          event.preventDefault();
          store.update({ deviceName: cleanDeviceName(name) });
          onBack();
        }}
      >
        <TextField
          icon="phone"
          label={t('settings.deviceName')}
          value={name}
          placeholder={defaultName}
          maxLength={DEVICE_NAME_MAX}
          onChange={setName}
        />
        <p className="soft">{t('settings.deviceNameHint', { name: defaultName })}</p>
        <Spacer />
        <div className="actions">
          <Button submit icon="check">
            {t('common.done')}
          </Button>
        </div>
      </form>
    </main>
  );
}

export function LanguageScreen({ onBack }: PageProps) {
  const { store, settings } = useSettings();
  const locales = Object.keys(LOCALES) as Locale[];
  return (
    <main className="screen">
      <Header title={t('settings.language')} back={backButton(onBack)} />
      <div role="radiogroup" aria-label={t('settings.language')}>
        {locales.map((locale) => (
          <label key={locale} className="row choice">
            <input
              type="radio"
              name="locale"
              checked={settings.locale === locale}
              onChange={() => {
                store.update({ locale });
              }}
            />
            <span className="grow" lang={locale}>
              {LOCALES[locale]}
            </span>
            <Icon name="check" />
          </label>
        ))}
      </div>
    </main>
  );
}

const QUESTIONS = ['help.background', 'help.original', 'help.privacy'] as const;

export function HelpScreen({ onBack }: PageProps) {
  return (
    <main className="screen">
      <Header title={t('settings.help')} back={backButton(onBack)} />
      {QUESTIONS.map((question) => {
        const answer: MessageKey = `${question}Text`;
        return (
          <section key={question} className="stack">
            <h3>{t(question)}</h3>
            <p className="soft">{t(answer)}</p>
          </section>
        );
      })}
    </main>
  );
}
