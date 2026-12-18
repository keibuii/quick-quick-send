import { useState } from 'react';

const SHOWN_MS = 2000;

/** Copies text; `copied` stays true for a moment to confirm it. */
export function useCopy(): { copied: boolean; copy: (text: string) => void } {
  const [copied, setCopied] = useState(false);
  const copy = (text: string) => {
    navigator.clipboard.writeText(text).then(
      () => {
        setCopied(true);
        setTimeout(() => {
          setCopied(false);
        }, SHOWN_MS);
      },
      () => {
        setCopied(false);
      },
    );
  };
  return { copied, copy };
}
