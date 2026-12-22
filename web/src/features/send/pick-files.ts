import { isAndroid } from '../../lib/device';

/**
 * Android opens the gallery only for pages that ask for photos and videos;
 * unfiltered, it offers the camera and the Files app. Phones mostly send
 * photos, so there other kinds of files are given up. Elsewhere there is no
 * filter: with one, iPhones hide the Files app, the only way to the untouched
 * HEIC photo (docs/design/06-web-client.md, platform notes).
 */
function accepted(): string {
  return isAndroid(navigator) ? 'image/*,video/*' : '';
}

/** Opens the system's file chooser. */
export function pickFiles(onPicked: (files: File[]) => void): void {
  const input = document.createElement('input');
  input.type = 'file';
  input.accept = accepted();
  input.multiple = true;
  input.hidden = true;
  input.onchange = () => {
    input.remove();
    onPicked([...(input.files ?? [])]);
  };
  input.oncancel = () => {
    input.remove();
  };
  // Safari may drop an input that is not part of the page before it answers.
  document.body.append(input);
  input.click();
}
