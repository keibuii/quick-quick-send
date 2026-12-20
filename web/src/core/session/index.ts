// A room session: everything between the UI and the relay.

export { checkSeat, createRoom, fetchLimits } from './api';
export type { ApiFailure, LimitsResponse, RoomCreated, SeatState } from './api';
export type { RoomEvent } from './events';
export type { FileEvent, FileFailure, FileInfo, TargetProgress } from './file-events';
export { HostCode } from './host-code';
export { HostSession } from './host-session';
export type { HostOptions } from './host-session';
export { MemberSession } from './member-session';
export type { MemberOptions } from './member-session';
export { fileInfo } from './manifest';
export type { PairingError } from './pairing';
export type { RoomSession, SessionDeps } from './room-session';
