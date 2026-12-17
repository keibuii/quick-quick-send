//! Whole frames: header + payload, plus a streaming decoder for byte streams
//! (WebTransport streams) and a one-shot decoder for message transports (WebSocket).

use bytes::{Buf, BufMut, Bytes, BytesMut};

use crate::binary::{DataChunk, FileDone, KeyWrap, NONCE_LEN, TAG_LEN};
use crate::control::ControlMessage;
use crate::error::DecodeError;
use crate::header::{Flags, FrameHeader, FrameLimits, HEADER_LEN};
use crate::msg_type::{MsgType, PayloadKind};

/// One frame. `payload` is a cheap-to-clone [`Bytes`] so fan-out shares it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub msg_type: MsgType,
    pub flags: Flags,
    pub peer_id: u32,
    pub payload: Bytes,
}

/// A frame payload decoded according to its `msg_type`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    Control(ControlMessage),
    /// SPAKE2 message, optionally prefixed by the `mode` byte (crypto-spec §2).
    PakeMsg(Bytes),
    /// 32-byte HMAC.
    KeyConfirm(Bytes),
    /// `nonce ‖ ciphertext ‖ tag`, opaque to the relay.
    Manifest(Bytes),
    KeyWrap(KeyWrap),
    DataChunk(DataChunk),
    FileDone(FileDone),
    /// Future `mesh`: opaque sealed payload.
    IdentityKey(Bytes),
    /// Future `mesh`: opaque sealed payload.
    Roster(Bytes),
}

const KEY_CONFIRM_LEN: usize = 32;

impl Frame {
    /// Builds a frame with the flags `msg_type` requires.
    #[must_use]
    pub fn new(msg_type: MsgType, peer_id: u32, payload: Bytes) -> Self {
        Self {
            msg_type,
            flags: Flags::for_msg_type(msg_type),
            peer_id,
            payload,
        }
    }

    /// Builds a JSON control frame.
    #[must_use]
    pub fn control(peer_id: u32, msg: &ControlMessage) -> Self {
        Self::new(msg.msg_type(), peer_id, Bytes::from(msg.encode_payload()))
    }

    /// Builds a `DATA_CHUNK` frame.
    #[must_use]
    pub fn data_chunk(peer_id: u32, chunk: &DataChunk) -> Self {
        let mut buf = BytesMut::with_capacity(chunk.encoded_len());
        chunk.encode(&mut buf);
        Self::new(MsgType::DataChunk, peer_id, buf.freeze())
    }

    /// Header for this frame.
    ///
    /// # Panics
    /// Never in practice: payloads are bounded by [`FrameLimits`] far below 4 GiB.
    #[must_use]
    pub fn header(&self) -> FrameHeader {
        FrameHeader {
            msg_type: self.msg_type,
            flags: self.flags,
            length: u32::try_from(self.payload.len()).unwrap_or(u32::MAX),
            peer_id: self.peer_id,
        }
    }

    /// Appends header + payload to `out`.
    pub fn encode(&self, out: &mut impl BufMut) {
        self.header().encode(out);
        out.put_slice(&self.payload);
    }

    /// Header + payload as one buffer.
    #[must_use]
    pub fn to_bytes(&self) -> Bytes {
        let mut buf = BytesMut::with_capacity(HEADER_LEN + self.payload.len());
        self.encode(&mut buf);
        buf.freeze()
    }

    /// Returns the same frame re-addressed to `peer_id` without copying the payload
    /// (the relay rewrites destination → source when forwarding).
    #[must_use]
    pub fn with_peer_id(&self, peer_id: u32) -> Self {
        Self {
            peer_id,
            ..self.clone()
        }
    }

    /// Decodes the payload according to `msg_type`.
    pub fn message(&self) -> Result<Message, DecodeError> {
        let t = self.msg_type;
        let p = &self.payload;
        let at_least = |n: usize, what: &str| {
            if p.len() < n {
                Err(DecodeError::invalid(t, what.to_owned()))
            } else {
                Ok(p.clone())
            }
        };
        match t.payload_kind() {
            None => Err(DecodeError::UnknownMsgType(t.to_u8())),
            Some(PayloadKind::Json) => ControlMessage::decode(t, p).map(Message::Control),
            Some(PayloadKind::Binary | PayloadKind::Encrypted) => match t {
                MsgType::PakeMsg => at_least(1, "empty PAKE message").map(Message::PakeMsg),
                MsgType::KeyConfirm if p.len() == KEY_CONFIRM_LEN => {
                    Ok(Message::KeyConfirm(p.clone()))
                }
                MsgType::KeyConfirm => Err(DecodeError::invalid(t, "MAC must be 32 bytes")),
                MsgType::Manifest => {
                    at_least(NONCE_LEN + TAG_LEN, "shorter than nonce + tag").map(Message::Manifest)
                }
                MsgType::KeyWrap => KeyWrap::decode(p).map(Message::KeyWrap),
                MsgType::DataChunk => DataChunk::decode(p).map(Message::DataChunk),
                MsgType::FileDone => FileDone::decode(p).map(Message::FileDone),
                MsgType::IdentityKey => at_least(NONCE_LEN + TAG_LEN, "shorter than nonce + tag")
                    .map(Message::IdentityKey),
                MsgType::Roster => {
                    at_least(NONCE_LEN + TAG_LEN, "shorter than nonce + tag").map(Message::Roster)
                }
                other => Err(DecodeError::invalid(other, "not a binary message")),
            },
        }
    }
}

/// Decodes exactly one frame from a complete message (one WebSocket binary message).
pub fn decode_frame(buf: &Bytes, limits: &FrameLimits) -> Result<Frame, DecodeError> {
    let header = FrameHeader::decode(buf, limits)?;
    let end = HEADER_LEN + header.length as usize;
    match buf.len().cmp(&end) {
        std::cmp::Ordering::Less => Err(DecodeError::TruncatedPayload),
        std::cmp::Ordering::Greater => Err(DecodeError::TrailingBytes),
        std::cmp::Ordering::Equal => Ok(Frame {
            msg_type: header.msg_type,
            flags: header.flags,
            peer_id: header.peer_id,
            payload: buf.slice(HEADER_LEN..end),
        }),
    }
}

/// Incremental decoder for a byte stream (WebTransport streams).
///
/// The header — including the length limit — is validated as soon as its 12
/// bytes arrive, so an oversized frame is rejected before its payload is buffered.
#[derive(Debug)]
pub struct FrameDecoder {
    limits: FrameLimits,
    header: Option<FrameHeader>,
}

impl FrameDecoder {
    #[must_use]
    pub const fn new(limits: FrameLimits) -> Self {
        Self {
            limits,
            header: None,
        }
    }

    /// Bytes needed before the next frame can complete (for buffer sizing).
    #[must_use]
    pub fn needed(&self, buffered: usize) -> usize {
        let total = self
            .header
            .map_or(HEADER_LEN, |h| HEADER_LEN + h.length as usize);
        total.saturating_sub(buffered)
    }

    /// Takes one complete frame off the front of `buf`, or returns `Ok(None)` if
    /// more bytes are needed. After an error the stream must be closed.
    pub fn decode(&mut self, buf: &mut BytesMut) -> Result<Option<Frame>, DecodeError> {
        let header = match self.header {
            Some(h) => h,
            None => {
                if buf.len() < HEADER_LEN {
                    return Ok(None);
                }
                let h = FrameHeader::decode(buf, &self.limits)?;
                self.header = Some(h);
                h
            }
        };
        let end = HEADER_LEN + header.length as usize;
        if buf.len() < end {
            buf.reserve(end - buf.len());
            return Ok(None);
        }
        self.header = None;
        buf.advance(HEADER_LEN);
        let payload = buf.split_to(header.length as usize).freeze();
        Ok(Some(Frame {
            msg_type: header.msg_type,
            flags: header.flags,
            peer_id: header.peer_id,
            payload,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binary::FileId;
    use crate::control::LockRoom;
    use crate::header::DEFAULT_CONTROL_FRAME_MAX;

    const LIMITS: FrameLimits = FrameLimits::new(1024, DEFAULT_CONTROL_FRAME_MAX);

    fn chunk_frame(index: u32) -> Frame {
        let chunk = DataChunk {
            file_id: FileId([1; 16]),
            chunk_index: index,
            sealed: Bytes::from(vec![index as u8; 40]),
        };
        Frame::data_chunk(0, &chunk)
    }

    #[test]
    fn stream_decoder_handles_split_and_coalesced_frames() {
        let a = Frame::control(1, &ControlMessage::LockRoom(LockRoom { locked: true }));
        let b = chunk_frame(3);
        let mut wire = BytesMut::new();
        a.encode(&mut wire);
        b.encode(&mut wire);
        let wire = wire.freeze();

        for split in 1..wire.len() {
            let mut dec = FrameDecoder::new(LIMITS);
            let mut buf = BytesMut::new();
            let mut out = Vec::new();
            for part in [&wire[..split], &wire[split..]] {
                buf.extend_from_slice(part);
                while let Some(f) = dec.decode(&mut buf).unwrap() {
                    out.push(f);
                }
            }
            assert_eq!(out, vec![a.clone(), b.clone()], "split at {split}");
            assert!(buf.is_empty());
        }
    }

    #[test]
    fn stream_decoder_rejects_oversized_frame_from_header_alone() {
        let mut big = chunk_frame(0).header();
        big.length = LIMITS.chunk_size + 65;
        let mut buf = BytesMut::new();
        big.encode(&mut buf);
        let mut dec = FrameDecoder::new(LIMITS);
        assert!(matches!(
            dec.decode(&mut buf),
            Err(DecodeError::LengthExceedsLimit { .. })
        ));
    }

    #[test]
    fn one_shot_decoder_requires_exact_length() {
        let bytes = chunk_frame(2).to_bytes();
        assert_eq!(decode_frame(&bytes, &LIMITS).unwrap(), chunk_frame(2));
        assert_eq!(
            decode_frame(&bytes.slice(..bytes.len() - 1), &LIMITS),
            Err(DecodeError::TruncatedPayload)
        );
        let mut longer = BytesMut::from(&bytes[..]);
        longer.put_u8(0);
        assert_eq!(
            decode_frame(&longer.freeze(), &LIMITS),
            Err(DecodeError::TrailingBytes)
        );
    }

    #[test]
    fn readdressing_shares_payload() {
        let f = chunk_frame(1);
        let g = f.with_peer_id(9);
        assert_eq!(g.peer_id, 9);
        assert_eq!(g.payload.as_ptr(), f.payload.as_ptr());
    }

    #[test]
    fn message_dispatches_on_type() {
        assert!(
            matches!(chunk_frame(4).message(), Ok(Message::DataChunk(c)) if c.chunk_index == 4)
        );
        let bad = Frame::new(MsgType::KeyConfirm, 1, Bytes::from_static(&[0; 31]));
        assert!(bad.message().is_err());
    }
}
