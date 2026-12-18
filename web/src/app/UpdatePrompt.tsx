import { useRegisterSW } from 'virtual:pwa-register/react';

import { t } from '../lib/i18n';

/**
 * Offers a new version instead of switching silently: reloading mid-transfer
 * would drop the session (docs/design/06-web-client.md §6).
 */
export function UpdatePrompt() {
  const {
    needRefresh: [needRefresh, setNeedRefresh],
    updateServiceWorker,
  } = useRegisterSW();

  if (!needRefresh) {
    return null;
  }
  return (
    <div className="update-prompt" role="status">
      <span>{t('update.available')}</span>
      <button type="button" onClick={() => void updateServiceWorker(true)}>
        {t('update.reload')}
      </button>
      <button
        type="button"
        onClick={() => {
          setNeedRefresh(false);
        }}
      >
        {t('update.later')}
      </button>
    </div>
  );
}
