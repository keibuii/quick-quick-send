import { en } from '../locales/en';
import { vi, type MessageKey, type Messages } from '../locales/vi';

export const LOCALES = { vi: 'Tiếng Việt', en: 'English' } as const;
export type Locale = keyof typeof LOCALES;
export type { MessageKey };
export type MessageParams = Readonly<Record<string, string | number>>;

const MESSAGES: Record<Locale, Messages> = { vi, en };

/** Between the singular and the plural text of a message that has a `{count}`. */
const PLURAL_SEPARATOR = ' | ';

let current: Locale = 'vi';

export function currentLocale(): Locale {
  return current;
}

/** The caller re-renders what is already on screen. */
export function setLocale(locale: Locale): void {
  current = locale;
}

/** The UI string for `key` in the current locale, with each `{name}` filled in. */
export function t(key: MessageKey, params: MessageParams = {}): string {
  const text = MESSAGES[current][key];
  const [one, many = one] = text.split(PLURAL_SEPARATOR);
  const chosen = (params.count === 1 ? one : many) ?? text;
  return chosen.replace(/\{(\w+)\}/g, (whole, name: string) => String(params[name] ?? whole));
}
