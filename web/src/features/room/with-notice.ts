import type { Notice, RoomState } from './state';

/** More at once would bury the screen. */
const MAX_NOTICES = 3;

export function withNotice(state: RoomState, notice: Notice): RoomState {
  const id = (state.notices.at(-1)?.id ?? 0) + 1;
  return { ...state, notices: [...state.notices, { ...notice, id }].slice(-MAX_NOTICES) };
}
