// Device names are typed on one device and shown on another, next to the
// approval prompt: the same rules as the relay's (crates/qqs-relay,
// room/device_name.rs), so a name cannot hide or reorder text.

/** Long enough for a person's name, short enough for a seat at the table. */
export const DEVICE_NAME_MAX = 24;

/** Format characters that hide text or reorder it. */
const HIDDEN = /[\u00ad\u061c\u180e\u200b-\u200f\u202a-\u202e\u2060-\u2069\ufeff]/gu;
// eslint-disable-next-line no-control-regex -- control characters are what is removed
const CONTROL = /[\u0000-\u0008\u000e-\u001f\u007f-\u009f]/gu;

export function cleanDeviceName(name: string): string {
  const visible = name.replace(HIDDEN, '').replace(CONTROL, '').replace(/\s+/gu, ' ').trim();
  return Array.from(visible).slice(0, DEVICE_NAME_MAX).join('');
}
