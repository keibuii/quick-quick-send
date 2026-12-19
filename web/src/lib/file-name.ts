// Names for writing received files. The manifest has already removed paths and
// invisible characters (core/session/manifest.ts).

/** The name with what Windows refuses replaced by `_`: an archive may be opened there. */
export function portableName(name: string): string {
  const cleaned = name.replace(/[<>:"/\\|?*]/g, '_').replace(/^[.\s]+|[.\s]+$/g, '');
  return cleaned === '' ? 'file' : cleaned;
}

/** `a.jpg` → `a (1).jpg`. */
export function numberedName(name: string, n: number): string {
  const dot = name.lastIndexOf('.');
  return dot > 0
    ? `${name.slice(0, dot)} (${String(n)})${name.slice(dot)}`
    : `${name} (${String(n)})`;
}

/** Portable names that differ even where upper and lower case are the same. */
export function uniqueFileNames(names: readonly string[]): string[] {
  const taken = new Set<string>();
  return names.map((original) => {
    const name = portableName(original);
    let candidate = name;
    for (let n = 1; taken.has(candidate.toLowerCase()); n += 1) {
      candidate = numberedName(name, n);
    }
    taken.add(candidate.toLowerCase());
    return candidate;
  });
}
