/** What the system's file chooser shows; '' for everything. */
export type Accept = '' | 'image/*,video/*';

/** Opens the system's file chooser. */
export function pickFiles(onPicked: (files: File[]) => void, accept: Accept = ''): void {
  const input = document.createElement('input');
  input.type = 'file';
  input.accept = accept;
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
