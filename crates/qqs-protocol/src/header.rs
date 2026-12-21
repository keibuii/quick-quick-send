//! 12-byte frame header:
//! `version(1) | msg_type(1) | flags(1) | reserved(1) | length(u32 BE) | peer_id(u32 BE)`.

use bytes::BufMut;

use crate::error::DecodeError;
use crate::msg_type::MsgType;

/// Header size in bytes.
pub const HEADER_LEN: usize = 12;

/// The only header `version` this codec speaks.
pub const PROTOCOL_VERSION: u8 = 2;

/// Spec default for `control_frame_max` (64 KiB). The relay reads the real value from config.
pub const DEFAULT_CONTROL_FRAME_MAX: u32 = 64 * 1024;

/// A `DATA_CHUNK` payload may exceed `chunk_size` by at most this many bytes
/// (`file_id` + `chunk_index` + GCM tag = 36, rounded up).
pub const DATA_CHUNK_OVERHEAD_MAX: u32 = 64;

/// Header flag bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Flags(u8);

impl Flags {
    /// bit0: the payload is end-to-end encrypted.
    pub const ENCRYPTED: Self = Self(0b0000_0001);
    pub const NONE: Self = Self(0);
    const KNOWN: u8 = Self::ENCRYPTED.0;

    /// Rejects bits this version does not define.
    pub const fn from_u8(bits: u8) -> Result<Self, DecodeError> {
        if bits & !Self::KNOWN != 0 {
            return Err(DecodeError::UnknownFlags(bits));
        }
        Ok(Self(bits))
    }

    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    #[must_use]
    pub const fn encrypted(self) -> bool {
        self.0 & Self::ENCRYPTED.0 != 0
    }

    /// The flags a message of this type must carry.
    #[must_use]
    pub const fn for_msg_type(msg_type: MsgType) -> Self {
        match msg_type.requires_encrypted_flag() {
            Some(true) => Self::ENCRYPTED,
            _ => Self::NONE,
        }
    }
}

/// Size limits applied before a payload is read. Values come from relay config
/// (`chunk_size`, `control_frame_max`) or from `limits` in `ROOM_JOINED`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameLimits {
    pub chunk_size: u32,
    pub control_frame_max: u32,
}

impl FrameLimits {
    #[must_use]
    pub const fn new(chunk_size: u32, control_frame_max: u32) -> Self {
        Self {
            chunk_size,
            control_frame_max,
        }
    }

    /// Largest payload allowed for `msg_type`.
    #[must_use]
    pub const fn max_payload(&self, msg_type: MsgType) -> u32 {
        match msg_type {
            MsgType::DataChunk => self.chunk_size.saturating_add(DATA_CHUNK_OVERHEAD_MAX),
            _ => self.control_frame_max,
        }
    }
}

/// A decoded, validated frame header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameHeader {
    pub msg_type: MsgType,
    pub flags: Flags,
    pub length: u32,
    pub peer_id: u32,
}

impl FrameHeader {
    /// Parses and validates the first [`HEADER_LEN`] bytes of `buf`.
    ///
    /// Checks version, reserved byte, flag bits, the `ENCRYPTED` flag against the
    /// message type, and `length` against `limits` — all before any payload is read.
    pub fn decode(buf: &[u8], limits: &FrameLimits) -> Result<Self, DecodeError> {
        let Some(h) = buf.first_chunk::<HEADER_LEN>() else {
            return Err(DecodeError::TruncatedHeader);
        };
        let [
            version,
            msg_type,
            flags,
            reserved,
            l0,
            l1,
            l2,
            l3,
            p0,
            p1,
            p2,
            p3,
        ] = *h;
        if version != PROTOCOL_VERSION {
            return Err(DecodeError::UnsupportedVersion(version));
        }
        if reserved != 0 {
            return Err(DecodeError::ReservedNonZero(reserved));
        }
        let msg_type = MsgType::from_u8(msg_type);
        let flags = Flags::from_u8(flags)?;
        if let Some(required) = msg_type.requires_encrypted_flag()
            && required != flags.encrypted()
        {
            return Err(DecodeError::FlagMismatch(msg_type));
        }
        let length = u32::from_be_bytes([l0, l1, l2, l3]);
        let limit = limits.max_payload(msg_type);
        if length > limit {
            return Err(DecodeError::LengthExceedsLimit {
                msg_type,
                length,
                limit,
            });
        }
        Ok(Self {
            msg_type,
            flags,
            length,
            peer_id: u32::from_be_bytes([p0, p1, p2, p3]),
        })
    }

    /// Appends the 12 header bytes to `out`.
    pub fn encode(&self, out: &mut impl BufMut) {
        out.put_u8(PROTOCOL_VERSION);
        out.put_u8(self.msg_type.to_u8());
        out.put_u8(self.flags.bits());
        out.put_u8(0);
        out.put_u32(self.length);
        out.put_u32(self.peer_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: FrameLimits = FrameLimits::new(1024 * 1024, DEFAULT_CONTROL_FRAME_MAX);

    fn header(msg_type: MsgType, length: u32) -> FrameHeader {
        FrameHeader {
            msg_type,
            flags: Flags::for_msg_type(msg_type),
            length,
            peer_id: 7,
        }
    }

    fn bytes(h: &FrameHeader) -> Vec<u8> {
        let mut v = Vec::new();
        h.encode(&mut v);
        v
    }

    #[test]
    fn header_round_trips() {
        let h = header(MsgType::DataChunk, 1_048_612);
        let b = bytes(&h);
        assert_eq!(b, [2, 0x25, 1, 0, 0x00, 0x10, 0x00, 0x24, 0, 0, 0, 7]);
        assert_eq!(FrameHeader::decode(&b, &LIMITS), Ok(h));
    }

    #[test]
    fn rejects_short_buffer() {
        assert_eq!(
            FrameHeader::decode(&[1, 2, 3], &LIMITS),
            Err(DecodeError::TruncatedHeader)
        );
    }

    #[test]
    fn rejects_bad_version_reserved_and_flags() {
        let mut b = bytes(&header(MsgType::Ping, 2));
        // Version 1 paired without the host's commitment (ADR-0012).
        b[0] = 1;
        assert_eq!(
            FrameHeader::decode(&b, &LIMITS),
            Err(DecodeError::UnsupportedVersion(1))
        );
        b[0] = PROTOCOL_VERSION;
        b[3] = 9;
        assert_eq!(
            FrameHeader::decode(&b, &LIMITS),
            Err(DecodeError::ReservedNonZero(9))
        );
        b[3] = 0;
        b[2] = 0b10;
        assert_eq!(
            FrameHeader::decode(&b, &LIMITS),
            Err(DecodeError::UnknownFlags(0b10))
        );
    }

    #[test]
    fn encrypted_flag_must_match_message_type() {
        let mut b = bytes(&header(MsgType::DataChunk, 40));
        b[2] = 0;
        assert_eq!(
            FrameHeader::decode(&b, &LIMITS),
            Err(DecodeError::FlagMismatch(MsgType::DataChunk))
        );
        let mut b = bytes(&header(MsgType::Hello, 2));
        b[2] = 1;
        assert_eq!(
            FrameHeader::decode(&b, &LIMITS),
            Err(DecodeError::FlagMismatch(MsgType::Hello))
        );
    }

    #[test]
    fn length_limit_depends_on_message_type() {
        let max_chunk = LIMITS.chunk_size + DATA_CHUNK_OVERHEAD_MAX;
        assert!(
            FrameHeader::decode(&bytes(&header(MsgType::DataChunk, max_chunk)), &LIMITS).is_ok()
        );
        assert!(matches!(
            FrameHeader::decode(&bytes(&header(MsgType::DataChunk, max_chunk + 1)), &LIMITS),
            Err(DecodeError::LengthExceedsLimit { .. })
        ));
        assert!(matches!(
            FrameHeader::decode(
                &bytes(&header(MsgType::Hello, DEFAULT_CONTROL_FRAME_MAX + 1)),
                &LIMITS
            ),
            Err(DecodeError::LengthExceedsLimit { .. })
        ));
    }

    #[test]
    fn unknown_type_uses_control_limit_and_any_known_flag() {
        let mut b = bytes(&header(MsgType::Unknown(0x7E), 10));
        assert_eq!(
            FrameHeader::decode(&b, &LIMITS).unwrap().msg_type,
            MsgType::Unknown(0x7E)
        );
        b[2] = 1;
        assert!(FrameHeader::decode(&b, &LIMITS).is_ok());
    }
}
