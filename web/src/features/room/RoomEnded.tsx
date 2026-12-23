import { t } from '../../lib/i18n';
import { wholeMinutes } from '../../lib/format-time';
import type { IconName } from '../../ui/Icon';
import { Message } from '../../ui/layout';
import { entryErrorText } from './errors';
import type { RoomEnd, RoomState } from './state';

interface RoomEndedProps {
  room: RoomState;
  end: RoomEnd;
  /** "24 of 48 files", if any were on their way. */
  summary: string | null;
}

interface Ending {
  icon: IconName;
  title: string;
  text: string | null;
  /** Something went wrong, rather than the room simply being over. */
  warning?: boolean;
}

export function RoomEnded({ room, end, summary }: RoomEndedProps) {
  const { icon, title, text, warning } = describe(room, end);
  return (
    <Message warning={warning === true} icon={icon} title={title}>
      {text !== null && <p>{text}</p>}
      {summary !== null && <p>{summary}</p>}
    </Message>
  );
}

function describe(room: RoomState, end: RoomEnd): Ending {
  const alert = { icon: 'alert', warning: true } as const;
  switch (end.kind) {
    case 'refused': {
      const { title, text } = entryErrorText(end.code);
      return { ...alert, title: t(title), text: t(text) };
    }
    case 'rejected':
      return { ...alert, title: t('end.rejected'), text: t('end.rejectedText') };
    case 'wrong_code':
      return { ...alert, title: t('end.wrongCode'), text: t('end.wrongCodeText') };
    case 'kicked':
      return { icon: 'leave', warning: true, title: t('end.kicked'), text: null };
    case 'closed':
      return { icon: 'leave', ...closed(end.reason) };
    case 'nobody_came':
      return { icon: 'timer', ...nobodyCame(room) };
    case 'away':
      return { icon: 'timer', ...away(room) };
  }
}

function nobodyCame({ roomCode, limits }: RoomState) {
  return {
    title: t('end.roomClosed', { code: roomCode }),
    text: limits && t('end.nobodyCame', { count: wholeMinutes(limits.idle_ttl_seconds) }),
  };
}

/** A room never outlives its host's seat, but it may outlive a member's. */
function away({ roomCode, role, limits }: RoomState) {
  const [title, text] =
    role === 'host'
      ? (['end.roomClosed', 'end.hostWasAway'] as const)
      : (['end.noReturn', 'end.memberWasAway'] as const);
  return {
    title: t(title, { code: roomCode }),
    text: limits && t(text, { count: wholeMinutes(limits.disconnect_grace_seconds) }),
  };
}

function closed(reason: Extract<RoomEnd, { kind: 'closed' }>['reason']) {
  switch (reason) {
    case 'closed_by_host':
      return { title: t('end.closedByHost'), text: null };
    case 'host_left':
      return { title: t('end.hostLeft'), text: null };
    case 'expired':
      return { title: t('end.expired'), text: t('end.expiredText') };
    case 'quota':
      return { title: t('end.quota'), text: t('end.expiredText') };
  }
}
