import { afterEach, describe, expect, it } from 'vitest';

import { en } from '../locales/en';
import { vi } from '../locales/vi';
import { setLocale, t } from './i18n';

afterEach(() => {
  setLocale('vi');
});

const placeholders = (text: string) =>
  [...new Set([...text.matchAll(/\{\w+\}/g)].map(([name]) => name))].sort();

describe('t', () => {
  it('speaks Vietnamese until told otherwise', () => {
    expect(t('common.done')).toBe('Xong');
    setLocale('en');
    expect(t('common.done')).toBe('Done');
  });

  it('fills in parameters', () => {
    expect(t('room.title', { code: '4821' })).toBe('Phòng 4821');
  });

  it('picks the singular for one', () => {
    setLocale('en');
    expect(t('common.files', { count: 1 })).toBe('1 file');
    expect(t('common.files', { count: 2 })).toBe('2 files');
  });
});

describe('locales', () => {
  it.each(Object.keys(vi) as (keyof typeof vi)[])('%s takes the same parameters', (key) => {
    expect(placeholders(en[key])).toEqual(placeholders(vi[key]));
  });
});
