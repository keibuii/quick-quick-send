//! Decode errors.

use crate::msg_type::MsgType;

/// Why a frame or payload could not be decoded.
///
/// Every variant maps to the wire error `PROTOCOL_VIOLATION`; [`DecodeError::code`]
/// gives a stable, language-neutral name used by `protocol/test-vectors`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    #[error("frame shorter than the 12-byte header")]
    TruncatedHeader,
    #[error("unsupported protocol version {0}")]
    UnsupportedVersion(u8),
    #[error("reserved header byte must be 0, got {0:#04x}")]
    ReservedNonZero(u8),
    #[error("unknown flag bits {0:#04x}")]
    UnknownFlags(u8),
    #[error("ENCRYPTED flag does not match message type {0:?}")]
    FlagMismatch(MsgType),
    #[error("payload length {length} exceeds limit {limit} for {msg_type:?}")]
    LengthExceedsLimit {
        msg_type: MsgType,
        length: u32,
        limit: u32,
    },
    #[error("payload shorter than header length")]
    TruncatedPayload,
    #[error("bytes after the end of the frame")]
    TrailingBytes,
    #[error("unknown message type {0:#04x}")]
    UnknownMsgType(u8),
    #[error("invalid {msg_type:?} payload: {reason}")]
    InvalidPayload { msg_type: MsgType, reason: String },
}

impl DecodeError {
    /// Stable snake_case name, shared with the TypeScript codec.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::TruncatedHeader => "truncated_header",
            Self::UnsupportedVersion(_) => "unsupported_version",
            Self::ReservedNonZero(_) => "reserved_nonzero",
            Self::UnknownFlags(_) => "unknown_flags",
            Self::FlagMismatch(_) => "flag_mismatch",
            Self::LengthExceedsLimit { .. } => "length_exceeds_limit",
            Self::TruncatedPayload => "truncated_payload",
            Self::TrailingBytes => "trailing_bytes",
            Self::UnknownMsgType(_) => "unknown_msg_type",
            Self::InvalidPayload { .. } => "invalid_payload",
        }
    }

    /// Whether the connection must be closed (vs. answering `ERROR` and going on).
    ///
    /// Framing errors leave the byte stream in an unknown state, so they are fatal.
    #[must_use]
    pub const fn is_fatal(&self) -> bool {
        !matches!(self, Self::UnknownMsgType(_) | Self::InvalidPayload { .. })
    }

    pub(crate) fn invalid(msg_type: MsgType, reason: impl Into<String>) -> Self {
        Self::InvalidPayload {
            msg_type,
            reason: reason.into(),
        }
    }
}
