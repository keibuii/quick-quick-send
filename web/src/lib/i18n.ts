import { vi, type MessageKey, type Messages } from '../locales/vi';

// One locale for now; adding English means another `Messages` object.
const messages: Messages = vi;

/** The UI string for `key` in the current locale. */
export function t(key: MessageKey): string {
  return messages[key];
}
