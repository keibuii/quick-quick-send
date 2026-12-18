const relayUrl: unknown = import.meta.env.VITE_RELAY_URL;

/** Set at build time; without it the relay shares this page's origin (the dev server's proxy). */
export const RELAY_ORIGIN =
  typeof relayUrl === 'string' && relayUrl !== '' ? new URL(relayUrl).origin : location.origin;
