//! QuickQuickSend wire protocol.
//!
//! Every message is a frame: a 12-byte big-endian header followed by `length`
//! bytes of payload. Control messages carry JSON payloads; pairing and file
//! data carry binary payloads. The spec lives in
//! `docs/design/03-wire-protocol.md`; both this codec and the TypeScript one
//! must pass `protocol/test-vectors`.
//!
//! This crate is pure: no I/O, no async runtime.
#![forbid(unsafe_code)]

mod binary;
mod control;
mod error;
mod frame;
mod header;
mod msg_type;

pub use binary::{DataChunk, FileDone, FileId, KeyWrap, NONCE_LEN, TAG_LEN, WrapAlg};
pub use control::{
    BudgetMode, Cancel, ChunkAck, ChunkRange, CloseRoom, ControlMessage, ErrorCode, ErrorMsg,
    FileAccept, FileAnnounce, FileAnnounceAck, FileReject, FileVerified, Hello, InviteUpdate,
    JoinRoom, Kick, LeaveRoom, Limits, LockRoom, PeerApprove, PeerJoined, PeerLeft, PeerLeftReason,
    Ping, RejectReason, ResumeRequest, Role, RoomClosed, RoomClosedReason, RoomJoined, SendPolicy,
};
pub use error::DecodeError;
pub use frame::{Frame, FrameDecoder, Message, decode_frame};
pub use header::{
    DATA_CHUNK_OVERHEAD_MAX, DEFAULT_CONTROL_FRAME_MAX, Flags, FrameHeader, FrameLimits,
    HEADER_LEN, PROTOCOL_VERSION,
};
pub use msg_type::{MsgType, PayloadKind};
