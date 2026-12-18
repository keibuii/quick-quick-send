// What the user chose on this device. Kept in localStorage: small, not
// secret, and needed before the first render.

import { LOCALES, setLocale, type Locale } from './i18n';

export interface Settings {
  /** Empty: use the kind of device. */
  deviceName: string;
  locale: Locale;
  /** Keep the screen on while files move. */
  keepAwake: boolean;
}

const KEY = 'qqs.settings';
const DEFAULTS: Settings = { deviceName: '', locale: 'vi', keepAwake: true };

/** Long enough for a person's name, short enough for a seat at the table. */
export const DEVICE_NAME_MAX = 24;

type KeyValueStore = Pick<Storage, 'getItem' | 'setItem'>;

export class SettingsStore {
  private settings: Settings;
  private readonly listeners = new Set<() => void>();

  constructor(private readonly storage: KeyValueStore | null) {
    this.settings = load(storage);
    setLocale(this.settings.locale);
  }

  readonly get = (): Settings => this.settings;

  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };

  update(change: Partial<Settings>): void {
    this.settings = { ...this.settings, ...change };
    setLocale(this.settings.locale);
    try {
      this.storage?.setItem(KEY, JSON.stringify(this.settings));
    } catch {
      // Storage is full or blocked: the choice still holds until the app closes.
    }
    for (const listener of this.listeners) {
      listener();
    }
  }
}

/** `null` where the browser blocks storage (some private modes). */
export function browserStorage(): KeyValueStore | null {
  try {
    return localStorage;
  } catch {
    return null;
  }
}

function load(storage: KeyValueStore | null): Settings {
  try {
    const saved: unknown = JSON.parse(storage?.getItem(KEY) ?? '{}');
    return typeof saved === 'object' && saved !== null ? merge(saved) : DEFAULTS;
  } catch {
    return DEFAULTS;
  }
}

function merge(saved: { deviceName?: unknown; locale?: unknown; keepAwake?: unknown }): Settings {
  const { deviceName, locale, keepAwake } = saved;
  return {
    deviceName: typeof deviceName === 'string' ? cleanDeviceName(deviceName) : DEFAULTS.deviceName,
    locale: typeof locale === 'string' && locale in LOCALES ? (locale as Locale) : DEFAULTS.locale,
    keepAwake: typeof keepAwake === 'boolean' ? keepAwake : DEFAULTS.keepAwake,
  };
}

export function cleanDeviceName(name: string): string {
  return Array.from(name.trim().replace(/\s+/g, ' ')).slice(0, DEVICE_NAME_MAX).join('');
}
