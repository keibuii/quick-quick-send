import { useEffect } from 'react';

import { t } from '../../lib/i18n';
import { IconButton } from '../../ui/controls';
import { useRoomStore } from './context';
import { errorText } from './errors';
import type { Notice, RoomState } from './state';

const SHOWN_MS = 8000;
/** Good news needs no action. */
const RECONNECTED_SHOWN_MS = 4000;

export function Notices({ notices }: Pick<RoomState, 'notices'>) {
  return (
    <div className="toasts" role="status">
      {notices.map((notice) => (
        <Toast key={notice.id} notice={notice} />
      ))}
    </div>
  );
}

function Toast({ notice }: { notice: Notice & { id: number } }) {
  const store = useRoomStore();
  const { id, kind } = notice;
  useEffect(() => {
    const timer = setTimeout(
      () => {
        store.dismissNotice(id);
      },
      kind === 'reconnected' ? RECONNECTED_SHOWN_MS : SHOWN_MS,
    );
    return () => {
      clearTimeout(timer);
    };
  }, [store, id, kind]);
  return (
    <div className="toast">
      <span className="grow">{noticeText(notice)}</span>
      <IconButton
        icon="close"
        label={t('common.close')}
        onClick={() => {
          store.dismissNotice(id);
        }}
      />
    </div>
  );
}

function noticeText(notice: Notice): string {
  switch (notice.kind) {
    case 'pin_wrong':
      return t('notice.pinWrong');
    case 'pin_exhausted':
      return t('notice.pinExhausted');
    case 'reconnected':
      return t('notice.reconnected');
    case 'refused':
      return t('notice.refused', { name: notice.name, reason: t(errorText(notice.code).title) });
    case 'failed':
      return t(`notice.${notice.reason}`, { name: notice.name });
    case 'relay':
      return t(errorText(notice.code).title);
  }
}
