// What a web page can tell about the device. Browsers hide the name its
// owner gave it ("Lan's iPhone"), so the kind of device has to do.

export interface BrowserInfo {
  userAgent: string;
  maxTouchPoints: number;
}

export type DeviceKind = 'iPhone' | 'iPad' | 'Android' | 'Mac' | 'Windows' | 'Linux' | 'Web';

export function deviceKind({ userAgent, maxTouchPoints }: BrowserInfo): DeviceKind {
  if (/iPhone|iPod/.test(userAgent)) {
    return 'iPhone';
  }
  // iPadOS says it is a Mac; no Mac has a touch screen.
  if (userAgent.includes('iPad') || (userAgent.includes('Macintosh') && maxTouchPoints > 1)) {
    return 'iPad';
  }
  const others = [/Android/, /Macintosh/, /Windows/, /Linux|CrOS/] as const;
  const kinds = ['Android', 'Mac', 'Windows', 'Linux'] as const;
  return kinds[others.findIndex((pattern) => pattern.test(userAgent))] ?? 'Web';
}

export function isIos(info: BrowserInfo): boolean {
  return ['iPhone', 'iPad'].includes(deviceKind(info));
}

export function isAndroid(info: BrowserInfo): boolean {
  return deviceKind(info) === 'Android';
}

/** Phones and tablets stop a page that is not on screen; computers rarely do. */
export function isMobile(info: BrowserInfo): boolean {
  return ['iPhone', 'iPad', 'Android'].includes(deviceKind(info));
}

/** Browsers inside chat apps: they often cannot save files. */
export function isInAppBrowser({ userAgent }: Pick<BrowserInfo, 'userAgent'>): boolean {
  return /Zalo|FBAN|FBAV|FB_IAB|Instagram|\bLine\//.test(userAgent);
}

interface UserAgentData {
  getHighEntropyValues(hints: string[]): Promise<{ model?: string }>;
}

/** The model where the browser tells it (Chrome on Android), else the kind. */
export async function detectDeviceName(
  info: BrowserInfo & { userAgentData?: UserAgentData },
): Promise<string> {
  const kind = deviceKind(info);
  if (kind !== 'Android') {
    return kind;
  }
  try {
    const { model } = (await info.userAgentData?.getHighEntropyValues(['model'])) ?? {};
    return model === undefined || model === '' ? kind : model;
  } catch {
    return kind;
  }
}
