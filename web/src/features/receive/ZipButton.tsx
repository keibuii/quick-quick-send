import { t } from '../../lib/i18n';
import { Button } from '../../ui/controls';
import type { SaveActions } from './use-save';

interface ZipButtonProps {
  again: boolean;
  actions: SaveActions;
}

export function ZipButton({ again, actions: { zip, zipping } }: ZipButtonProps) {
  const label = again ? 'receive.zipAgain' : 'receive.zip';
  return (
    <Button icon="zip" quiet disabled={zipping} onClick={() => void zip()}>
      {t(zipping ? 'receive.zipping' : label)}
    </Button>
  );
}
