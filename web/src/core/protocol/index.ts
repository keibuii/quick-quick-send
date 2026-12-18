// Wire protocol codec (docs/design/03-wire-protocol.md), the TypeScript twin
// of crates/qqs-protocol. Both must pass protocol/test-vectors/frames.json.

export { fileIdBytes, parseFileId, TAG_LEN, NONCE_LEN, WRAP_ALG } from './binary';
export type { DataChunk, FileDone, FileId, KeyWrap } from './binary';
export { ERROR_CODES, errorCodeSchema, limitsSchema, sendPolicySchema } from './control-schema';
export type {
  ControlBody,
  ControlMessage,
  ControlType,
  ErrorCode,
  Limits,
  SendPolicy,
} from './control-schema';
export { isFatal } from './errors';
export type { DecodeError, DecodeErrorCode } from './errors';
export { decodeFrame, encodeFrame, frameOf, FrameDecoder } from './frame';
export type { Frame } from './frame';
export { DEFAULT_CONTROL_FRAME_MAX, HEADER_LEN, PROTOCOL_VERSION } from './header';
export type { FrameLimits } from './header';
export { decodeMessage, encodeMessage, isControlMessage } from './message';
export type { BinaryMessage, Message } from './message';
export { isMsgTypeName, MSG_TYPES, msgTypeName } from './msg-type';
export type { MsgTypeName } from './msg-type';
