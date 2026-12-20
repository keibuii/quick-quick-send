//! JSON control messages (`docs/design/09-api-and-data-flow.md` §5.1).
//!
//! The message type lives in the frame header, so payloads carry no tag.
//! Unknown JSON fields are ignored (forward compatibility); optional fields
//! are omitted when absent.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::binary::FileId;
use crate::error::DecodeError;
use crate::msg_type::MsgType;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Host,
    Member,
}

/// Who may send files to whom; enforced by the relay (ADR-0007).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SendPolicy {
    HostOnly,
    HostAndMembers,
    /// Reserved; the MVP relay answers `POLICY_NOT_SUPPORTED`.
    Mesh,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BudgetMode {
    Normal,
    Saver,
    Paused,
}

/// Limits announced in `ROOM_JOINED` (same fields as `GET /api/v1/limits`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    pub mode: BudgetMode,
    pub max_file_size: u64,
    pub max_files_per_room: u32,
    pub max_room_upload: u64,
    pub max_receivers: u32,
    pub chunk_size: u32,
    /// A room nobody has entered closes after this long.
    pub idle_ttl_seconds: u32,
    /// How long a disconnected peer keeps its seat, and the room its host.
    pub disconnect_grace_seconds: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub protocol_version: u8,
    pub capabilities: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinRoom {
    pub room_code: String,
    pub role: Role,
    pub device_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invite_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_token: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomJoined {
    pub peer_id: u32,
    pub session_token: String,
    pub limits: Limits,
    pub send_policy: SendPolicy,
    /// Host only: members that still hold a seat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub members: Option<Vec<u32>>,
    /// Host only: when the room closes unless somebody enters; absent once
    /// anybody has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_seconds_left: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerJoined {
    pub peer_id: u32,
    pub device_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invite_id: Option<String>,
    pub reconnect: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeerLeftReason {
    Left,
    Disconnected,
    Kicked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerLeft {
    pub peer_id: u32,
    pub reason: PeerLeftReason,
    pub grace_seconds: u32,
}

/// Header `peer_id` names the member being approved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerApprove {
    pub approved: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kick {
    pub peer_id: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockRoom {
    pub locked: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoomClosedReason {
    HostLeft,
    Expired,
    Quota,
    ClosedByHost,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomClosed {
    pub reason: RoomClosedReason,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct InviteUpdate {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub add: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remove: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_code: Option<bool>,
}

/// The host ends the room for everybody; a lost connection never sends this.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloseRoom {}

/// A member gives up its seat for good.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaveRoom {}

/// `PING` / `PONG`; `ts` is ms since the Unix epoch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ping {
    pub ts: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileAnnounce {
    pub file_id: FileId,
    pub size: u64,
    pub chunk_size: u32,
    pub total_chunks: u32,
    /// Destination `peer_id`s; never empty.
    pub targets: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileAnnounceAck {
    pub file_id: FileId,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<ErrorCode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileAccept {
    pub file_id: FileId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RejectReason {
    User,
    InsufficientStorage,
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileReject {
    pub file_id: FileId,
    pub reason: RejectReason,
}

/// Half-open chunk range `[start, end)`, encoded as a 2-element JSON array.
pub type ChunkRange = [u32; 2];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChunkAck {
    pub file_id: FileId,
    pub ranges: Vec<ChunkRange>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResumeRequest {
    pub file_id: FileId,
    pub missing: Vec<ChunkRange>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileVerified {
    pub file_id: FileId,
    pub ok: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cancel {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_id: Option<FileId>,
    pub reason: String,
}

/// Wire error codes (error-code table in `docs/design/07-limits-and-quota.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    FileTooLarge,
    TooManyFiles,
    RoomQuotaExceeded,
    RoomFull,
    RoomLocked,
    IpQuotaExceeded,
    RateLimited,
    ServerBusy,
    BudgetExhausted,
    ProtocolViolation,
    OriginNotAllowed,
    InviteInvalid,
    PolicyViolation,
    PolicyNotSupported,
    /// A code added by a newer peer.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorMsg {
    pub code: ErrorCode,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_id: Option<FileId>,
    /// Seconds before retrying.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_after: Option<u32>,
}

/// Any JSON control message, keyed by the header `msg_type`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlMessage {
    Hello(Hello),
    JoinRoom(JoinRoom),
    RoomJoined(RoomJoined),
    PeerJoined(PeerJoined),
    PeerLeft(PeerLeft),
    PeerApprove(PeerApprove),
    Kick(Kick),
    LockRoom(LockRoom),
    RoomClosed(RoomClosed),
    InviteUpdate(InviteUpdate),
    CloseRoom(CloseRoom),
    LeaveRoom(LeaveRoom),
    Ping(Ping),
    Pong(Ping),
    FileAnnounce(FileAnnounce),
    FileAnnounceAck(FileAnnounceAck),
    FileAccept(FileAccept),
    FileReject(FileReject),
    ChunkAck(ChunkAck),
    ResumeRequest(ResumeRequest),
    FileVerified(FileVerified),
    Cancel(Cancel),
    Error(ErrorMsg),
}

macro_rules! control_messages {
    ($($variant:ident),* $(,)?) => {
        impl ControlMessage {
            /// The header `msg_type` for this message.
            #[must_use]
            pub const fn msg_type(&self) -> MsgType {
                match self {
                    $(Self::$variant(_) => MsgType::$variant,)*
                    Self::Pong(_) => MsgType::Pong,
                    Self::Error(_) => MsgType::Error,
                }
            }

            /// Parses and validates a JSON payload for `msg_type`.
            ///
            /// Fails with [`DecodeError::UnknownMsgType`] for unknown codes and with
            /// [`DecodeError::InvalidPayload`] for binary types or bad JSON.
            pub fn decode(msg_type: MsgType, payload: &[u8]) -> Result<Self, DecodeError> {
                let msg = match msg_type {
                    $(MsgType::$variant => Self::$variant(parse(msg_type, payload)?),)*
                    MsgType::Pong => Self::Pong(parse(msg_type, payload)?),
                    MsgType::Error => Self::Error(parse(msg_type, payload)?),
                    MsgType::Unknown(code) => return Err(DecodeError::UnknownMsgType(code)),
                    other => return Err(DecodeError::invalid(other, "not a JSON message")),
                };
                msg.validate()?;
                Ok(msg)
            }

            /// Serializes the payload (without header).
            #[must_use]
            pub fn encode_payload(&self) -> Vec<u8> {
                match self {
                    $(Self::$variant(m) => to_json(m),)*
                    Self::Pong(m) => to_json(m),
                    Self::Error(m) => to_json(m),
                }
            }
        }
    };
}

control_messages!(
    Hello,
    JoinRoom,
    RoomJoined,
    PeerJoined,
    PeerLeft,
    PeerApprove,
    Kick,
    LockRoom,
    RoomClosed,
    InviteUpdate,
    CloseRoom,
    LeaveRoom,
    Ping,
    FileAnnounce,
    FileAnnounceAck,
    FileAccept,
    FileReject,
    ChunkAck,
    ResumeRequest,
    FileVerified,
    Cancel,
);

impl ControlMessage {
    /// Semantic checks serde cannot express.
    fn validate(&self) -> Result<(), DecodeError> {
        let t = self.msg_type();
        match self {
            Self::FileAnnounce(m) => {
                if m.targets.is_empty() {
                    return Err(DecodeError::invalid(t, "targets is empty"));
                }
                if m.chunk_size == 0 {
                    return Err(DecodeError::invalid(t, "chunk_size is 0"));
                }
                if m.size.div_ceil(u64::from(m.chunk_size)) != u64::from(m.total_chunks) {
                    return Err(DecodeError::invalid(t, "total_chunks does not match size"));
                }
            }
            Self::ChunkAck(m) => check_ranges(t, &m.ranges)?,
            Self::ResumeRequest(m) => check_ranges(t, &m.missing)?,
            Self::JoinRoom(m) if m.role == Role::Host && m.host_token.is_none() => {
                return Err(DecodeError::invalid(
                    t,
                    "host_token is required for role host",
                ));
            }
            _ => {}
        }
        Ok(())
    }
}

/// Ranges must be non-empty, sorted and merged: `start < end`, and each range
/// starts after the previous one ends (adjacent ranges must be merged).
fn check_ranges(t: MsgType, ranges: &[ChunkRange]) -> Result<(), DecodeError> {
    let mut prev_end: Option<u32> = None;
    for &[start, end] in ranges {
        if start >= end {
            return Err(DecodeError::invalid(t, "empty or reversed range"));
        }
        if prev_end.is_some_and(|p| start <= p) {
            return Err(DecodeError::invalid(t, "ranges not sorted and merged"));
        }
        prev_end = Some(end);
    }
    Ok(())
}

fn parse<T: DeserializeOwned>(t: MsgType, payload: &[u8]) -> Result<T, DecodeError> {
    serde_json::from_slice(payload).map_err(|e| DecodeError::invalid(t, e.to_string()))
}

fn to_json<T: Serialize>(m: &T) -> Vec<u8> {
    // Plain structs with string keys cannot fail to serialize.
    serde_json::to_vec(m).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "000102030405060708090a0b0c0d0e0f";

    fn decode(t: MsgType, json: &str) -> Result<ControlMessage, DecodeError> {
        ControlMessage::decode(t, json.as_bytes())
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let m = decode(MsgType::LockRoom, r#"{"locked":true,"future":1}"#).unwrap();
        assert_eq!(m, ControlMessage::LockRoom(LockRoom { locked: true }));
    }

    #[test]
    fn round_trip_keeps_message() {
        let m = ControlMessage::JoinRoom(JoinRoom {
            room_code: "4821".into(),
            role: Role::Member,
            device_name: "iPhone".into(),
            host_token: None,
            invite_id: Some("k3Zp9q".into()),
            session_token: None,
        });
        let json = m.encode_payload();
        assert_eq!(
            std::str::from_utf8(&json).unwrap(),
            r#"{"room_code":"4821","role":"member","device_name":"iPhone","invite_id":"k3Zp9q"}"#
        );
        assert_eq!(ControlMessage::decode(MsgType::JoinRoom, &json).unwrap(), m);
    }

    #[test]
    fn host_join_requires_token() {
        let r = decode(
            MsgType::JoinRoom,
            r#"{"room_code":"1","role":"host","device_name":"a"}"#,
        );
        assert!(matches!(r, Err(DecodeError::InvalidPayload { .. })));
    }

    #[test]
    fn file_announce_checks_targets_and_chunk_count() {
        let ok = format!(
            r#"{{"file_id":"{ID}","size":5242881,"chunk_size":1048576,"total_chunks":6,"targets":[1]}}"#
        );
        assert!(decode(MsgType::FileAnnounce, &ok).is_ok());
        assert!(decode(MsgType::FileAnnounce, &ok.replace("[1]", "[]")).is_err());
        assert!(decode(MsgType::FileAnnounce, &ok.replace(":6,", ":5,")).is_err());
    }

    #[test]
    fn ranges_must_be_sorted_and_merged() {
        let ack = |r: &str| {
            decode(
                MsgType::ChunkAck,
                &format!(r#"{{"file_id":"{ID}","ranges":{r}}}"#),
            )
        };
        assert!(ack("[[0,4],[6,9]]").is_ok());
        assert!(ack("[]").is_ok());
        assert!(ack("[[0,4],[4,9]]").is_err());
        assert!(ack("[[6,9],[0,4]]").is_err());
        assert!(ack("[[3,3]]").is_err());
    }

    #[test]
    fn unknown_error_code_is_tolerated() {
        let m = decode(MsgType::Error, r#"{"code":"NEW_CODE","message":"x"}"#).unwrap();
        assert!(matches!(
            m,
            ControlMessage::Error(ErrorMsg {
                code: ErrorCode::Unknown,
                ..
            })
        ));
    }

    #[test]
    fn binary_and_unknown_types_are_rejected() {
        assert!(matches!(
            decode(MsgType::DataChunk, "{}"),
            Err(DecodeError::InvalidPayload { .. })
        ));
        assert_eq!(
            decode(MsgType::Unknown(0x7E), "{}"),
            Err(DecodeError::UnknownMsgType(0x7E))
        );
    }
}
