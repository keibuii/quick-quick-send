//! Binary payload layouts (`docs/design/09-api-and-data-flow.md` §5.2).
//!
//! The relay only needs the clear-text prefix (`file_id`, `chunk_index`,
//! `wrap_alg`); the sealed remainder is kept as an opaque [`Bytes`] slice so
//! fan-out never copies it.

use std::fmt;

use bytes::{BufMut, Bytes};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::DecodeError;
use crate::msg_type::MsgType;

/// AES-GCM tag length.
pub const TAG_LEN: usize = 16;
/// AES-GCM nonce length.
pub const NONCE_LEN: usize = 12;
/// Wrapped `file_key` (AES-256 key) length.
const WRAPPED_KEY_LEN: usize = 32;
/// SHA-256 digest length.
const SHA256_LEN: usize = 32;

/// 128-bit random file identifier: 16 raw bytes in binary payloads,
/// 32 lowercase hex characters in JSON.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FileId(pub [u8; 16]);

impl FileId {
    pub const LEN: usize = 16;

    /// Parses exactly 32 lowercase hex characters.
    pub fn from_hex(s: &str) -> Option<Self> {
        let pairs: &[[u8; 2]; 16] = s.as_bytes().as_chunks::<2>().0.try_into().ok()?;
        if s.len() != 32 {
            return None;
        }
        let mut out = [0u8; 16];
        for (o, &[hi, lo]) in out.iter_mut().zip(pairs) {
            *o = (hex_val(hi)? << 4) | hex_val(lo)?;
        }
        Some(Self(out))
    }

    fn read(payload: &[u8], msg_type: MsgType) -> Result<Self, DecodeError> {
        payload
            .first_chunk::<16>()
            .map(|b| Self(*b))
            .ok_or_else(|| DecodeError::invalid(msg_type, "missing file_id"))
    }
}

const fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    }
}

impl fmt::Display for FileId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

impl fmt::Debug for FileId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FileId({self})")
    }
}

impl Serialize for FileId {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for FileId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = std::borrow::Cow::<str>::deserialize(d)?;
        Self::from_hex(&s)
            .ok_or_else(|| serde::de::Error::custom("file_id must be 32 lowercase hex characters"))
    }
}

/// `DATA_CHUNK`: `file_id(16) ‖ chunk_index(u32 BE) ‖ ciphertext ‖ tag(16)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataChunk {
    pub file_id: FileId,
    pub chunk_index: u32,
    /// `ciphertext ‖ tag`, at least [`TAG_LEN`] bytes.
    pub sealed: Bytes,
}

impl DataChunk {
    const PREFIX: usize = FileId::LEN + 4;

    pub fn decode(payload: &Bytes) -> Result<Self, DecodeError> {
        let t = MsgType::DataChunk;
        if payload.len() < Self::PREFIX + TAG_LEN {
            return Err(DecodeError::invalid(
                t,
                "shorter than file_id + chunk_index + tag",
            ));
        }
        let file_id = FileId::read(payload, t)?;
        let idx = payload
            .get(FileId::LEN..Self::PREFIX)
            .and_then(|s| <[u8; 4]>::try_from(s).ok())
            .ok_or_else(|| DecodeError::invalid(t, "missing chunk_index"))?;
        Ok(Self {
            file_id,
            chunk_index: u32::from_be_bytes(idx),
            sealed: payload.slice(Self::PREFIX..),
        })
    }

    pub fn encode(&self, out: &mut impl BufMut) {
        out.put_slice(&self.file_id.0);
        out.put_u32(self.chunk_index);
        out.put_slice(&self.sealed);
    }

    #[must_use]
    pub fn encoded_len(&self) -> usize {
        Self::PREFIX + self.sealed.len()
    }
}

/// `KEY_WRAP` key-wrapping algorithm (`crypto-spec.md` §4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WrapAlg {
    /// 0x01: wrapped with the host–member `pair_key`.
    PairKey,
    /// 0x02: wrapped with a member–member `member_key` (future `mesh`).
    MemberKey,
    /// Unknown: the relay forwards it, the receiving client answers `FILE_REJECT unsupported`.
    Unknown(u8),
}

impl WrapAlg {
    #[must_use]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            0x01 => Self::PairKey,
            0x02 => Self::MemberKey,
            other => Self::Unknown(other),
        }
    }

    #[must_use]
    pub const fn to_u8(self) -> u8 {
        match self {
            Self::PairKey => 0x01,
            Self::MemberKey => 0x02,
            Self::Unknown(v) => v,
        }
    }
}

/// `KEY_WRAP`: `file_id(16) ‖ wrap_alg(1) ‖ nonce(12) ‖ wrapped_file_key(32) ‖ tag(16)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyWrap {
    pub file_id: FileId,
    pub wrap_alg: WrapAlg,
    /// `nonce ‖ wrapped_file_key ‖ tag`; exactly 60 bytes for known algorithms.
    pub sealed: Bytes,
}

impl KeyWrap {
    const PREFIX: usize = FileId::LEN + 1;
    const SEALED_LEN: usize = NONCE_LEN + WRAPPED_KEY_LEN + TAG_LEN;

    pub fn decode(payload: &Bytes) -> Result<Self, DecodeError> {
        let t = MsgType::KeyWrap;
        let file_id = FileId::read(payload, t)?;
        let alg = payload
            .get(FileId::LEN)
            .copied()
            .ok_or_else(|| DecodeError::invalid(t, "missing wrap_alg"))?;
        let wrap_alg = WrapAlg::from_u8(alg);
        let sealed = payload.slice(Self::PREFIX..);
        if !matches!(wrap_alg, WrapAlg::Unknown(_)) && sealed.len() != Self::SEALED_LEN {
            return Err(DecodeError::invalid(t, "sealed key must be 60 bytes"));
        }
        Ok(Self {
            file_id,
            wrap_alg,
            sealed,
        })
    }

    pub fn encode(&self, out: &mut impl BufMut) {
        out.put_slice(&self.file_id.0);
        out.put_u8(self.wrap_alg.to_u8());
        out.put_slice(&self.sealed);
    }
}

/// `FILE_DONE`: `file_id(16) ‖ encrypted_sha256(32) ‖ tag(16)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileDone {
    pub file_id: FileId,
    /// `encrypted_sha256 ‖ tag`, exactly 48 bytes.
    pub sealed: Bytes,
}

impl FileDone {
    const SEALED_LEN: usize = SHA256_LEN + TAG_LEN;

    pub fn decode(payload: &Bytes) -> Result<Self, DecodeError> {
        let t = MsgType::FileDone;
        let file_id = FileId::read(payload, t)?;
        let sealed = payload.slice(FileId::LEN..);
        if sealed.len() != Self::SEALED_LEN {
            return Err(DecodeError::invalid(t, "sealed hash must be 48 bytes"));
        }
        Ok(Self { file_id, sealed })
    }

    pub fn encode(&self, out: &mut impl BufMut) {
        out.put_slice(&self.file_id.0);
        out.put_slice(&self.sealed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: FileId = FileId([0xAB; 16]);

    #[test]
    fn file_id_hex_is_lowercase_32_chars() {
        let hex = "abababababababababababababababab";
        assert_eq!(ID.to_string(), hex);
        assert_eq!(FileId::from_hex(hex), Some(ID));
        assert_eq!(FileId::from_hex(&hex.to_uppercase()), None);
        assert_eq!(FileId::from_hex(&hex[..30]), None);
        assert_eq!(serde_json::to_string(&ID).unwrap(), format!("\"{hex}\""));
    }

    #[test]
    fn data_chunk_slices_without_copy() {
        let mut v = Vec::new();
        DataChunk {
            file_id: ID,
            chunk_index: 5,
            sealed: Bytes::from(vec![9; 20]),
        }
        .encode(&mut v);
        let payload = Bytes::from(v);
        let c = DataChunk::decode(&payload).unwrap();
        assert_eq!((c.file_id, c.chunk_index, c.sealed.len()), (ID, 5, 20));
        assert_eq!(c.sealed.as_ptr(), payload[20..].as_ptr());
    }

    #[test]
    fn data_chunk_needs_room_for_tag() {
        let payload = Bytes::from(vec![0; 20 + TAG_LEN - 1]);
        assert!(DataChunk::decode(&payload).is_err());
    }

    #[test]
    fn key_wrap_checks_size_only_for_known_algorithms() {
        let mut v = ID.0.to_vec();
        v.push(0x01);
        v.extend([0; 59]);
        assert!(KeyWrap::decode(&Bytes::from(v.clone())).is_err());
        v[16] = 0x09;
        let k = KeyWrap::decode(&Bytes::from(v)).unwrap();
        assert_eq!(k.wrap_alg, WrapAlg::Unknown(0x09));
    }

    #[test]
    fn file_done_requires_exact_length() {
        let mut v = ID.0.to_vec();
        v.extend([0; 48]);
        assert!(FileDone::decode(&Bytes::from(v.clone())).is_ok());
        v.push(0);
        assert!(FileDone::decode(&Bytes::from(v)).is_err());
    }
}
