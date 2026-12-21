//! A simulated receiver: takes broadcast chunks, asks the owner for the gaps
//! (`RESUME_REQUEST`) once `FILE_DONE` has arrived and the data has gone
//! quiet, then checks the file digest and answers `FILE_VERIFIED`.
//!
//! It waits for quiet because `FILE_DONE` travels on the control lane and
//! can overtake the last chunks; asking at once would resend them twice.

use std::time::{Duration, Instant};

use anyhow::bail;
use qqs_protocol::{
    ChunkAck, ChunkRange, ControlMessage, FileVerified, Frame, Message, ResumeRequest, TAG_LEN,
};

use crate::client::Conn;
use crate::payload::{ChunkBook, FilePlan, Sha256Digest};

/// Quiet time after which a receiver that knows it has gaps asks (again).
const RESUME_QUIET: Duration = Duration::from_millis(500);
/// Quiet time after which a receiver gives up.
const STALL: Duration = Duration::from_secs(60);
/// About a minute of asking without getting the gaps filled.
const MAX_RESUME_REQUESTS: u32 = 120;
/// `CHUNK_ACK` batching of the wire protocol spec: every ~16 chunks or ~200 ms.
/// It also tells the owner the file is still moving when the relay paces it.
const ACK_EVERY: usize = 16;
const ACK_INTERVAL: Duration = Duration::from_millis(200);

/// When to stop reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Until {
    /// The file is complete and verified.
    Verified,
    /// This many chunks have arrived (to simulate a drop mid-transfer).
    Chunks(u32),
}

#[derive(Debug)]
pub struct Receiver {
    plan: FilePlan,
    book: ChunkBook,
    /// From `FILE_DONE`.
    expected: Option<Sha256Digest>,
    /// Read rate cap in Mbit/s (0 = none), to play a slow device.
    read_mbps: f64,
    first_chunk: Option<Instant>,
    /// Received since the last `CHUNK_ACK`, in arrival order.
    unacked: Vec<u32>,
    last_ack: Instant,
    pub plain_bytes: u64,
    /// When the last missing chunk arrived.
    pub completed: Option<Instant>,
    pub resume_requests: u32,
    pub verified: Option<bool>,
}

impl Receiver {
    #[must_use]
    pub fn new(plan: FilePlan, read_mbps: f64) -> Self {
        Self {
            book: ChunkBook::new(&plan),
            plan,
            expected: None,
            read_mbps,
            first_chunk: None,
            unacked: Vec::new(),
            last_ack: Instant::now(),
            plain_bytes: 0,
            completed: None,
            resume_requests: 0,
            verified: None,
        }
    }

    #[must_use]
    pub fn chunks(&self) -> u32 {
        self.book.received()
    }

    #[must_use]
    pub fn missing_chunks(&self) -> u32 {
        self.plan.total_chunks() - self.book.received()
    }

    /// Reads from `conn` until `until`; fails if the stream stalls.
    pub async fn run(&mut self, conn: &mut Conn, until: Until) -> anyhow::Result<()> {
        loop {
            if self.is_done(until) {
                return Ok(());
            }
            let wait = if self.expected.is_some() {
                RESUME_QUIET
            } else {
                STALL
            };
            let Some(frame) = conn.recv_within(wait).await else {
                self.on_quiet(conn).await?;
                continue;
            };
            self.on_frame(conn, &frame).await?;
        }
    }

    fn is_done(&self, until: Until) -> bool {
        match until {
            Until::Verified => self.verified.is_some(),
            Until::Chunks(n) => self.book.received() >= n,
        }
    }

    async fn on_frame(&mut self, conn: &mut Conn, frame: &Frame) -> anyhow::Result<()> {
        match frame.message() {
            Ok(Message::DataChunk(c)) if c.file_id == self.plan.file_id => {
                if self.book.record(c.chunk_index, &c.sealed) {
                    self.plain_bytes += (c.sealed.len() - TAG_LEN) as u64;
                    let first = *self.first_chunk.get_or_insert_with(Instant::now);
                    pace(first, self.plain_bytes, self.read_mbps).await;
                    self.unacked.push(c.chunk_index);
                    self.ack_if_due(conn).await?;
                }
                self.verify_if_complete(conn).await
            }
            Ok(Message::FileDone(done)) if done.file_id == self.plan.file_id => {
                self.expected = done.sealed.get(..32).and_then(|d| d.try_into().ok());
                self.verify_if_complete(conn).await
            }
            Ok(Message::Control(ControlMessage::Error(e))) => {
                bail!("relay error {:?}: {}", e.code, e.message)
            }
            Ok(Message::Control(ControlMessage::Cancel(c))) => {
                bail!("file cancelled: {}", c.reason)
            }
            _ => Ok(()),
        }
    }

    async fn on_quiet(&mut self, conn: &mut Conn) -> anyhow::Result<()> {
        if self.expected.is_none() {
            bail!(
                "receiver stalled with {}/{} chunks",
                self.book.received(),
                self.plan.total_chunks()
            );
        }
        if self.resume_requests > MAX_RESUME_REQUESTS {
            bail!(
                "resend never completed: {} chunks missing",
                self.missing_chunks()
            );
        }
        self.request_missing(conn).await
    }

    async fn ack_if_due(&mut self, conn: &mut Conn) -> anyhow::Result<()> {
        if self.unacked.len() < ACK_EVERY && self.last_ack.elapsed() < ACK_INTERVAL {
            return Ok(());
        }
        let ack = ControlMessage::ChunkAck(ChunkAck {
            file_id: self.plan.file_id,
            ranges: ranges(&mut self.unacked),
        });
        self.unacked.clear();
        self.last_ack = Instant::now();
        conn.send(&Frame::control(0, &ack)).await
    }

    /// Asks the owner for every gap; the relay routes it to the owner.
    pub async fn request_missing(&mut self, conn: &mut Conn) -> anyhow::Result<()> {
        let request = ControlMessage::ResumeRequest(ResumeRequest {
            file_id: self.plan.file_id,
            missing: self.book.missing(),
        });
        self.resume_requests += 1;
        conn.send(&Frame::control(0, &request)).await
    }

    async fn verify_if_complete(&mut self, conn: &mut Conn) -> anyhow::Result<()> {
        if !self.book.is_complete() || self.verified.is_some() {
            return Ok(());
        }
        self.completed.get_or_insert_with(Instant::now);
        let Some(expected) = self.expected else {
            return Ok(());
        };
        let ok = !self.plan.verify || self.book.file_digest() == Some(expected);
        self.verified = Some(ok);
        let verified = ControlMessage::FileVerified(FileVerified {
            file_id: self.plan.file_id,
            ok,
        });
        conn.send(&Frame::control(0, &verified)).await
    }
}

/// Sleeps so that `bytes` since `start` do not exceed `mbps` (0 = no limit).
pub async fn pace(start: Instant, bytes: u64, mbps: f64) {
    if mbps > 0.0 {
        let due = start + Duration::from_secs_f64(bytes as f64 * 8.0 / (mbps * 1e6));
        tokio::time::sleep_until(due.into()).await;
    }
}

/// Sorts `indices` and merges them into half-open `[start, end)` ranges.
fn ranges(indices: &mut [u32]) -> Vec<ChunkRange> {
    indices.sort_unstable();
    let mut out: Vec<ChunkRange> = Vec::new();
    for &i in indices.iter() {
        match out.last_mut() {
            Some(last) if last[1] == i => last[1] = i + 1,
            _ => out.push([i, i + 1]),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::ranges;

    #[test]
    fn merges_indices_into_half_open_ranges() {
        assert_eq!(
            ranges(&mut [5, 1, 2, 3, 7, 8]),
            vec![[1, 4], [5, 6], [7, 9]]
        );
        assert!(ranges(&mut []).is_empty());
    }
}
