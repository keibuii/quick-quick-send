import { t } from '../lib/i18n';
import { Message } from '../ui/layout';

export function ConnectingScreen() {
  return (
    <main className="screen">
      <Message icon="clock" title={t('join.connecting')} />
    </main>
  );
}
