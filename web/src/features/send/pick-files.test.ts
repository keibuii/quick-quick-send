// @vitest-environment happy-dom
import { afterEach, expect, it, vi } from 'vitest';

import { pickFiles } from './pick-files';

afterEach(() => {
  vi.restoreAllMocks();
});

it.each([
  ['the gallery', 'Mozilla/5.0 (Android 16; Mobile; rv:150.0) Firefox/150.0', 'image/*,video/*'],
  ['any file', 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X)', ''],
  ['any file', 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)', ''],
])('asks for %s on %s', (_what, userAgent, accept) => {
  vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(userAgent);
  const opened: string[] = [];
  vi.spyOn(HTMLInputElement.prototype, 'click').mockImplementation(function (
    this: HTMLInputElement,
  ) {
    opened.push(this.accept);
  });
  pickFiles(() => undefined);
  expect(opened).toEqual([accept]);
});
