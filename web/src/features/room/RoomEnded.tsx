import { t, type MessageKey } from '../../lib/i18n';
import { Message } from '../../ui/layout';
import { joinErrorText, type ErrorText } from './errors';
import type { RoomEnd } from './state';

interface RoomEndedProps {
  end: RoomEnd;
  /** "24 of 48 files", if any were on their way. */
  summary: string | null;
}

export function RoomEnded({ end, summary }: RoomEndedProps) {
  const { title, text } = describe(end);
  return (
    <Message warning={end.kind !== 'closed'} icon={icon(end)} title={t(title)}>
      {text !== null && <p>{t(text)}</p>}
      {summary !== null && <p>{summary}</p>}
    </Message>
  );
}

function icon({ kind }: RoomEnd) {
  return kind === 'closed' || kind === 'kicked' ? 'leave' : 'alert';
}

function describe(end: RoomEnd): ErrorText | { title: MessageKey; text: MessageKey | null } {
  switch (end.kind) {
    case 'refused':
      return joinErrorText(end.code);
    case 'rejected':
      return { title: 'end.rejected', text: 'end.rejectedText' };
    case 'kicked':
      return { title: 'end.kicked', text: null };
    case 'wrong_code':
      return { title: 'end.wrongCode', text: 'end.wrongCodeText' };
    case 'closed':
      return closed(end.reason);
  }
}

function closed(reason: Extract<RoomEnd, { kind: 'closed' }>['reason']) {
  switch (reason) {
    case 'closed_by_host':
      return { title: 'end.closedByHost', text: null } as const;
    case 'host_left':
      return { title: 'end.hostLeft', text: null } as const;
    case 'expired':
      return { title: 'end.expired', text: 'end.expiredText' } as const;
    case 'quota':
      return { title: 'end.quota', text: 'end.expiredText' } as const;
  }
}
