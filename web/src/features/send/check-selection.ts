import type { Limits } from '../../core/protocol';
import type { RoomState } from '../room/state';

export interface Selection {
  files: File[];
  /** How many were left out, and why. */
  tooLarge: number;
  tooMany: number;
  overTotal: number;
}

/**
 * Keeps what the relay would accept, so the user hears about limits before
 * sending. The relay still has the last word.
 */
export function checkSelection(
  picked: readonly File[],
  limits: Limits,
  announced: { files: number; bytes: number },
): Selection {
  const selection: Selection = { files: [], tooLarge: 0, tooMany: 0, overTotal: 0 };
  let { files, bytes } = announced;
  for (const file of picked) {
    if (file.size > limits.max_file_size) {
      selection.tooLarge += 1;
    } else if (files >= limits.max_files_per_room) {
      selection.tooMany += 1;
    } else if (bytes + file.size > limits.max_room_upload) {
      selection.overTotal += 1;
    } else {
      selection.files.push(file);
      files += 1;
      bytes += file.size;
    }
  }
  return selection;
}

/** What already counts against the room's limits, whoever sent it. */
export function announcedSoFar({ outgoing, incoming }: RoomState) {
  const infos = [...outgoing.values(), ...incoming.values()].map((f) => f.info);
  return { files: infos.length, bytes: infos.reduce((total, info) => total + info.size, 0) };
}
