//! `msg_type` byte of the frame header.

/// Message kind carried in header byte 1.
///
/// Unknown codes decode to [`MsgType::Unknown`] instead of failing, so a peer
/// can skip the frame and answer with `ERROR` (versioning section of `docs/design/03-wire-protocol.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MsgType {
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
    Pong,
    PakeMsg,
    KeyConfirm,
    IdentityKey,
    Roster,
    FileAnnounce,
    Manifest,
    FileAccept,
    FileReject,
    KeyWrap,
    DataChunk,
    ChunkAck,
    ResumeRequest,
    FileDone,
    FileVerified,
    FileAnnounceAck,
    Cancel,
    Error,
    Unknown(u8),
}

/// How a message's payload is encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PayloadKind {
    /// UTF-8 JSON, sent in clear (`ENCRYPTED` flag must be 0).
    Json,
    /// Binary, sent in clear (`ENCRYPTED` flag must be 0).
    Binary,
    /// Binary, end-to-end encrypted (`ENCRYPTED` flag must be 1).
    Encrypted,
}

macro_rules! msg_types {
    ($($variant:ident = $code:literal, $name:literal, $kind:ident;)*) => {
        impl MsgType {
            /// Decodes the header byte. Never fails: unknown codes are kept.
            #[must_use]
            pub const fn from_u8(code: u8) -> Self {
                match code {
                    $($code => Self::$variant,)*
                    other => Self::Unknown(other),
                }
            }

            /// The header byte for this message type.
            #[must_use]
            pub const fn to_u8(self) -> u8 {
                match self {
                    $(Self::$variant => $code,)*
                    Self::Unknown(code) => code,
                }
            }

            /// Spec name, e.g. `"DATA_CHUNK"`. `None` for unknown codes.
            #[must_use]
            pub const fn name(self) -> Option<&'static str> {
                match self {
                    $(Self::$variant => Some($name),)*
                    Self::Unknown(_) => None,
                }
            }

            /// Looks a message type up by its spec name.
            #[must_use]
            pub fn from_name(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Self::$variant),)*
                    _ => None,
                }
            }

            /// Payload encoding. `None` for unknown codes.
            #[must_use]
            pub const fn payload_kind(self) -> Option<PayloadKind> {
                match self {
                    $(Self::$variant => Some(PayloadKind::$kind),)*
                    Self::Unknown(_) => None,
                }
            }

            /// Every known message type, in code order.
            pub const ALL: &'static [MsgType] = &[$(Self::$variant,)*];
        }
    };
}

msg_types! {
    Hello           = 0x01, "HELLO",             Json;
    JoinRoom        = 0x02, "JOIN_ROOM",         Json;
    RoomJoined      = 0x03, "ROOM_JOINED",       Json;
    PeerJoined      = 0x04, "PEER_JOINED",       Json;
    PeerLeft        = 0x05, "PEER_LEFT",         Json;
    PeerApprove     = 0x06, "PEER_APPROVE",      Json;
    Kick            = 0x07, "KICK",              Json;
    LockRoom        = 0x08, "LOCK_ROOM",         Json;
    RoomClosed      = 0x09, "ROOM_CLOSED",       Json;
    InviteUpdate    = 0x0A, "INVITE_UPDATE",     Json;
    CloseRoom       = 0x0B, "CLOSE_ROOM",        Json;
    LeaveRoom       = 0x0C, "LEAVE_ROOM",        Json;
    Ping            = 0x0E, "PING",              Json;
    Pong            = 0x0F, "PONG",              Json;
    PakeMsg         = 0x10, "PAKE_MSG",          Binary;
    KeyConfirm      = 0x11, "KEY_CONFIRM",       Binary;
    IdentityKey     = 0x12, "IDENTITY_KEY",      Encrypted;
    Roster          = 0x13, "ROSTER",            Encrypted;
    FileAnnounce    = 0x20, "FILE_ANNOUNCE",     Json;
    Manifest        = 0x21, "MANIFEST",          Encrypted;
    FileAccept      = 0x22, "FILE_ACCEPT",       Json;
    FileReject      = 0x23, "FILE_REJECT",       Json;
    KeyWrap         = 0x24, "KEY_WRAP",          Encrypted;
    DataChunk       = 0x25, "DATA_CHUNK",        Encrypted;
    ChunkAck        = 0x26, "CHUNK_ACK",         Json;
    ResumeRequest   = 0x27, "RESUME_REQUEST",    Json;
    FileDone        = 0x28, "FILE_DONE",         Encrypted;
    FileVerified    = 0x29, "FILE_VERIFIED",     Json;
    FileAnnounceAck = 0x2A, "FILE_ANNOUNCE_ACK", Json;
    Cancel          = 0x30, "CANCEL",            Json;
    Error           = 0x3F, "ERROR",             Json;
}

impl MsgType {
    /// Whether the header `ENCRYPTED` flag must be set. `None` for unknown codes.
    #[must_use]
    pub const fn requires_encrypted_flag(self) -> Option<bool> {
        match self.payload_kind() {
            Some(PayloadKind::Encrypted) => Some(true),
            Some(PayloadKind::Json | PayloadKind::Binary) => Some(false),
            None => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_known_code_round_trips() {
        for &t in MsgType::ALL {
            assert_eq!(MsgType::from_u8(t.to_u8()), t);
            assert_eq!(MsgType::from_name(t.name().unwrap()), Some(t));
        }
    }

    #[test]
    fn codes_are_unique() {
        let mut codes: Vec<u8> = MsgType::ALL.iter().map(|t| t.to_u8()).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), MsgType::ALL.len());
    }

    #[test]
    fn unknown_code_is_preserved() {
        assert_eq!(MsgType::from_u8(0x7E), MsgType::Unknown(0x7E));
        assert_eq!(MsgType::Unknown(0x7E).to_u8(), 0x7E);
        assert_eq!(MsgType::Unknown(0x7E).payload_kind(), None);
    }
}
