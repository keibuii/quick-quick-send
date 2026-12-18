/**
 * Opens the system's file chooser. No `accept` filter: with one, iPhones hide
 * the Files app, the only way to the untouched HEIC photo
 * (docs/design/06-web-client.md, platform notes).
 */
export function pickFiles(onPicked: (files: File[]) => void): void {
  const input = document.createElement('input');
  input.type = 'file';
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
