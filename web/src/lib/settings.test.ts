import { afterEach, describe, expect, it } from 'vitest';

import { setLocale, t } from './i18n';
import { cleanDeviceName, SettingsStore } from './settings';

function memoryStorage(initial: Record<string, string> = {}) {
  const values = new Map(Object.entries(initial));
  return {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => {
      values.set(key, value);
    },
  };
}

afterEach(() => {
  setLocale('vi');
});

describe('SettingsStore', () => {
  it('remembers choices and tells listeners', () => {
    const storage = memoryStorage();
    const store = new SettingsStore(storage);
    let calls = 0;
    store.subscribe(() => (calls += 1));
    store.update({ deviceName: 'Lan', keepAwake: false });
    expect(calls).toBe(1);
    expect(new SettingsStore(storage).get()).toEqual({
      deviceName: 'Lan',
      locale: 'vi',
      keepAwake: false,
    });
  });

  it('switches the language at once', () => {
    new SettingsStore(null).update({ locale: 'en' });
    expect(t('common.done')).toBe('Done');
  });

  it.each(['not json', 'null', '{"locale":"xx","deviceName":3,"keepAwake":"no"}'])(
    'falls back to defaults for %s',
    (saved) => {
      const store = new SettingsStore(memoryStorage({ 'qqs.settings': saved }));
      expect(store.get()).toEqual({ deviceName: '', locale: 'vi', keepAwake: true });
    },
  );

  it('works when the browser refuses to store', () => {
    const store = new SettingsStore({
      getItem: () => null,
      setItem: () => {
        throw new Error('quota');
      },
    });
    store.update({ deviceName: 'Lan' });
    expect(store.get().deviceName).toBe('Lan');
  });
});

describe('cleanDeviceName', () => {
  it('trims, joins spaces and cuts long names', () => {
    expect(cleanDeviceName('  Máy   của Lan ')).toBe('Máy của Lan');
    expect(Array.from(cleanDeviceName('🐼'.repeat(40)))).toHaveLength(24);
  });
});
