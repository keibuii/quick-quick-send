// Short authentication string: 4 emoji both screens show (crypto-spec §3).

/** Index → emoji, based on the Matrix SAS list. Order is part of the spec. */
export const SAS_EMOJI = [
  '🐶',
  '🐱',
  '🦁',
  '🐎',
  '🦄',
  '🐷',
  '🐘',
  '🐰',
  '🐼',
  '🐓',
  '🐧',
  '🐢',
  '🐟',
  '🐙',
  '🦋',
  '🌷',
  '🌳',
  '🌵',
  '🍄',
  '🌏',
  '🌙',
  '☁️',
  '🔥',
  '🍌',
  '🍎',
  '🍓',
  '🌽',
  '🍕',
  '🎂',
  '❤️',
  '😀',
  '🤖',
  '🎩',
  '👓',
  '🔧',
  '🎅',
  '👍',
  '☂️',
  '⌛',
  '⏰',
  '🎁',
  '💡',
  '📕',
  '✏️',
  '📎',
  '✂️',
  '🔒',
  '🔑',
  '🔨',
  '☎️',
  '🏁',
  '🚂',
  '🚲',
  '✈️',
  '🚀',
  '🏆',
  '⚽',
  '🎸',
  '🎺',
  '🔔',
  '⚓',
  '🎧',
  '📁',
  '📌',
] as const;

const SAS_COUNT = 4;
const BITS_PER_EMOJI = 6;

/** Four 6-bit indices from the first 24 bits of `sas_seed`, most significant first. */
export function sasIndices(sasSeed: Uint8Array): number[] {
  const n = ((sasSeed[0] ?? 0) << 16) | ((sasSeed[1] ?? 0) << 8) | (sasSeed[2] ?? 0);
  return Array.from({ length: SAS_COUNT }, (_, i) => {
    const shift = BITS_PER_EMOJI * (SAS_COUNT - 1 - i);
    return (n >>> shift) & 0x3f;
  });
}

export function sasEmoji(sasSeed: Uint8Array): string[] {
  return sasIndices(sasSeed).map((i) => SAS_EMOJI[i] ?? '');
}
