import { isMobile } from '../../lib/device';
import { t } from '../../lib/i18n';
import { Button } from '../../ui/controls';
import { Message, Sheet } from '../../ui/layout';

/** Shown once per room, at the first send: leaving the app stops everyone. */
export function KeepOpenSheet({ onClose }: { onClose: () => void }) {
  const mobile = isMobile(navigator);
  const title = t(mobile ? 'keepOpen.title' : 'keepOpen.titleDesktop');
  return (
    <Sheet label={title} onClose={onClose}>
      <Message warning icon={mobile ? 'phone' : 'alert'} title={title}>
        {t(mobile ? 'keepOpen.text' : 'keepOpen.textDesktop')}
      </Message>
      <div className="actions">
        <Button icon="check" onClick={onClose}>
          {t('common.understood')}
        </Button>
      </div>
    </Sheet>
  );
}
