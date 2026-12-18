import { t } from '../lib/i18n';
import { UpdatePrompt } from './UpdatePrompt';

export function App() {
  return (
    <main className="home">
      <h1>{t('app.title')}</h1>
      <p>{t('app.tagline')}</p>
      <p className="muted">{t('app.underConstruction')}</p>
      <UpdatePrompt />
    </main>
  );
}
