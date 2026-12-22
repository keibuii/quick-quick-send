// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { useFilePicker } from './use-file-picker';

const ANDROID = 'Mozilla/5.0 (Android 16; Mobile; rv:150.0) Gecko/150.0 Firefox/150.0';
const IPHONE = 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X)';

function Picker() {
  const { pick, chooser } = useFilePicker(() => undefined);
  return (
    <>
      <button type="button" onClick={pick}>
        pick
      </button>
      {chooser}
    </>
  );
}

const click = (name: string) => fireEvent.click(screen.getByRole('button', { name }));

/** The `accept` of every system chooser opened. */
let opened: string[];

beforeEach(() => {
  opened = [];
  vi.spyOn(HTMLInputElement.prototype, 'click').mockImplementation(function (
    this: HTMLInputElement,
  ) {
    opened.push(this.accept);
  });
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe('useFilePicker', () => {
  it('asks Android users what to choose, so that the gallery is offered', () => {
    vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(ANDROID);
    render(<Picker />);
    click('pick');
    expect(opened).toEqual([]);
    click('Ảnh và video');
    expect(opened).toEqual(['image/*,video/*']);
    expect(screen.queryByRole('dialog')).toBeNull();
    click('pick');
    click('File bất kỳ');
    expect(opened).toEqual(['image/*,video/*', '']);
  });

  it('opens the unfiltered chooser at once on an iPhone', () => {
    vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(IPHONE);
    render(<Picker />);
    click('pick');
    expect(opened).toEqual(['']);
  });
});
