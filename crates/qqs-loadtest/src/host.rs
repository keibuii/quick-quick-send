//! The simulated file owner: admits members, announces one file, sends it,
//! then answers `RESUME_REQUEST` until every target has sent `FILE_VERIFIED`.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use bytes::{Bytes, BytesMut};
use qqs_protocol::{
    ChunkRange, ControlMessage, DataChunk, ErrorCode, FileAnnounce, FileDone, Frame, KeyWrap,
    Message, MsgType, PeerApprove, TAG_LEN, WrapAlg,
};

use crate::client::Conn;
use crate::payload::{ChunkBook, FilePlan, Sha256Digest};
use crate::receiver::pace;

/// How long the owner waits for feedback after `FILE_DONE` before giving up.
const FEEDBACK_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug)]
pub struct Host {
    pub conn: Conn,
    pub plan: FilePlan,
    /// Chunks sent again because a receiver asked.
    pub resent_chunks: u64,
    /// Set once the whole file has been sent.
    digest: Option<Sha256Digest>,
}

/// How each target ended.
#[derive(Debug, Default)]
pub struct Outcome {
    pub verified: Vec<u32>,
    pub failed: Vec<u32>,
}

impl Host {
    #[must_use]
    pub fn new(conn: Conn, plan: FilePlan) -> Self {
        Self {
            conn,
            plan,
            resent_chunks: 0,
            digest: None,
        }
    }

    /// Waits for `count` members to join and approves each.
    pub async fn admit(&mut self, count: usize) -> anyhow::Result<Vec<u32>> {
        let mut members = Vec::new();
        while members.len() < count {
            let frame = self.conn.expect(MsgType::PeerJoined).await?;
            if let Ok(Message::Control(ControlMessage::PeerJoined(p))) = frame.message() {
                let approve = ControlMessage::PeerApprove(PeerApprove { approved: true });
                self.conn.send(&Frame::control(p.peer_id, &approve)).await?;
                members.push(p.peer_id);
            }
        }
        Ok(members)
    }

    /// Announces the file to `targets`; `Err(code)` when the relay refuses it.
    pub async fn announce(&mut self, targets: &[u32]) -> anyhow::Result<Result<(), ErrorCode>> {
        let announce = ControlMessage::FileAnnounce(FileAnnounce {
            file_id: self.plan.file_id,
            size: self.plan.size,
            chunk_size: self.plan.chunk_size,
            total_chunks: self.plan.total_chunks(),
            targets: targets.to_vec(),
        });
        self.conn.send(&Frame::control(0, &announce)).await?;
        let frame = self.conn.expect(MsgType::FileAnnounceAck).await?;
        let Ok(Message::Control(ControlMessage::FileAnnounceAck(ack))) = frame.message() else {
            bail!("bad FILE_ANNOUNCE_ACK");
        };
        Ok(match ack.code {
            Some(code) if !ack.ok => Err(code),
            _ => Ok(()),
        })
    }

    /// Hands each target the (fake) wrapped file key, which subscribes it.
    pub async fn wrap_keys(&mut self, targets: &[u32]) -> anyhow::Result<()> {
        for &to in targets {
            let wrap = KeyWrap {
                file_id: self.plan.file_id,
                wrap_alg: WrapAlg::PairKey,
                sealed: Bytes::from(vec![7u8; 60]),
            };
            let mut buf = BytesMut::new();
            wrap.encode(&mut buf);
            self.conn
                .send(&Frame::new(MsgType::KeyWrap, to, buf.freeze()))
                .await?;
        }
        Ok(())
    }

    /// Broadcasts every chunk at most at `mbps` (0 = no cap), then `FILE_DONE`.
    pub async fn send_file(&mut self, mbps: f64) -> anyhow::Result<()> {
        let mut book = ChunkBook::new(&self.plan);
        let start = Instant::now();
        let mut sent = 0;
        for index in 0..self.plan.total_chunks() {
            let sealed = self.send_chunk(0, index).await?;
            book.record(index, &sealed);
            sent += self.plan.plain_len(index);
            pace(start, sent, mbps).await;
        }
        self.digest = Some(book.file_digest().context("a chunk was never sent")?);
        self.send_done(0).await
    }

    async fn send_chunk(&mut self, to: u32, index: u32) -> anyhow::Result<Bytes> {
        let chunk = DataChunk {
            file_id: self.plan.file_id,
            chunk_index: index,
            sealed: self.plan.sealed_chunk(index),
        };
        self.conn.send(&Frame::data_chunk(to, &chunk)).await?;
        Ok(chunk.sealed)
    }

    /// `FILE_DONE` to `to` (0 = every target). The digest travels where the
    /// real client puts the sealed file hash.
    async fn send_done(&mut self, to: u32) -> anyhow::Result<()> {
        let digest = self.digest.context("FILE_DONE before the file was sent")?;
        let mut sealed = digest.to_vec();
        sealed.resize(digest.len() + TAG_LEN, 0);
        let done = FileDone {
            file_id: self.plan.file_id,
            sealed: Bytes::from(sealed),
        };
        let mut buf = BytesMut::new();
        done.encode(&mut buf);
        self.conn
            .send(&Frame::new(MsgType::FileDone, to, buf.freeze()))
            .await
    }

    /// Resends what targets ask for until each has verified the file.
    pub async fn serve_until_verified(&mut self, targets: &[u32]) -> anyhow::Result<Outcome> {
        let mut waiting: HashSet<u32> = targets.iter().copied().collect();
        let mut outcome = Outcome::default();
        while !waiting.is_empty() {
            let Some(frame) = self.conn.recv_within(FEEDBACK_TIMEOUT).await else {
                bail!("{} target(s) never verified the file", waiting.len());
            };
            let from = frame.peer_id;
            match frame.message() {
                Ok(Message::Control(ControlMessage::ResumeRequest(r))) => {
                    self.resend(from, &r.missing).await?;
                }
                Ok(Message::Control(ControlMessage::FileVerified(v))) if waiting.remove(&from) => {
                    let list = if v.ok {
                        &mut outcome.verified
                    } else {
                        &mut outcome.failed
                    };
                    list.push(from);
                }
                Ok(Message::Control(ControlMessage::Error(e))) => {
                    bail!("relay error {:?}: {}", e.code, e.message)
                }
                _ => {}
            }
        }
        Ok(outcome)
    }

    /// Sends `ranges` to `to` alone, then `FILE_DONE` again, which a
    /// receiver that was offline at the end has never seen.
    async fn resend(&mut self, to: u32, ranges: &[ChunkRange]) -> anyhow::Result<()> {
        for &[start, end] in ranges {
            for index in start..end.min(self.plan.total_chunks()) {
                self.send_chunk(to, index).await?;
                self.resent_chunks += 1;
            }
        }
        self.send_done(to).await
    }
}
