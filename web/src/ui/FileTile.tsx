import { useEffect, useRef, useState } from 'react';

import { Icon } from './Icon';

/** `IMG_2041.heic` → `HEIC`. */
function extension(name: string): string {
  const dot = name.lastIndexOf('.');
  return dot > 0 ? name.slice(dot + 1, dot + 6).toUpperCase() : '';
}

/** A photo as itself, anything else by its extension. */
export function FileTile({ file }: { file: File }) {
  const image = useRef<HTMLImageElement>(null);
  // Not every browser can draw every format (HEIC).
  const [broken, setBroken] = useState(false);
  const drawable = file.type.startsWith('image/') && !broken;
  useEffect(() => {
    const element = image.current;
    if (!drawable || element === null) {
      return undefined;
    }
    const url = URL.createObjectURL(file);
    element.src = url;
    return () => {
      URL.revokeObjectURL(url);
    };
  }, [file, drawable]);
  if (!drawable) {
    return <span title={file.name}>{extension(file.name) || <Icon name="file" />}</span>;
  }
  return (
    <img
      ref={image}
      alt={file.name}
      decoding="async"
      loading="lazy"
      onError={() => {
        setBroken(true);
      }}
    />
  );
}
