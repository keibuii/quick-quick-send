import { describe, expect, it } from 'vitest';

import { detectDeviceName, deviceKind, isInAppBrowser, isMobile } from './device';

const IPHONE = 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X) AppleWebKit/605.1.15';
const MAC = 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36';
const ANDROID = 'Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 Chrome/140 Mobile';

describe('deviceKind', () => {
  it.each([
    [IPHONE, 5, 'iPhone'],
    [MAC, 0, 'Mac'],
    [MAC, 5, 'iPad'],
    [ANDROID, 5, 'Android'],
    ['Mozilla/5.0 (Windows NT 10.0; Win64; x64)', 10, 'Windows'],
    ['Mozilla/5.0 (X11; Linux x86_64)', 0, 'Linux'],
    ['something else', 0, 'Web'],
  ])('%s with %i touch points is %s', (userAgent, maxTouchPoints, kind) => {
    expect(deviceKind({ userAgent, maxTouchPoints })).toBe(kind);
  });

  it('tells phones and tablets from computers', () => {
    expect(isMobile({ userAgent: MAC, maxTouchPoints: 5 })).toBe(true);
    expect(isMobile({ userAgent: MAC, maxTouchPoints: 0 })).toBe(false);
  });
});

describe('detectDeviceName', () => {
  const android = { userAgent: ANDROID, maxTouchPoints: 5 };

  it('uses the Android model when the browser tells it', async () => {
    const userAgentData = { getHighEntropyValues: () => Promise.resolve({ model: 'Pixel 8' }) };
    expect(await detectDeviceName({ ...android, userAgentData })).toBe('Pixel 8');
  });

  it('falls back to the kind when the model is hidden or refused', async () => {
    const hidden = { getHighEntropyValues: () => Promise.resolve({ model: '' }) };
    const refused = { getHighEntropyValues: () => Promise.reject(new Error('blocked')) };
    expect(await detectDeviceName(android)).toBe('Android');
    expect(await detectDeviceName({ ...android, userAgentData: hidden })).toBe('Android');
    expect(await detectDeviceName({ ...android, userAgentData: refused })).toBe('Android');
  });
});

describe('isInAppBrowser', () => {
  it('spots chat apps but not real browsers', () => {
    expect(isInAppBrowser({ userAgent: `${IPHONE} Zalo iOS/25.1` })).toBe(true);
    expect(isInAppBrowser({ userAgent: `${IPHONE} [FBAN/MessengerForiOS;FBAV/500]` })).toBe(true);
    expect(isInAppBrowser({ userAgent: IPHONE })).toBe(false);
  });
});
