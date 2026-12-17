//! Room registry and the per-room actor (docs/design/05-relay-server.md).
//!
//! One task owns all room state. Connections send it [`RoomCmd`]s over a
//! bounded channel; when the actor pauses (a live subscriber's queue is full)
//! the channel fills and the sender's transport stops being read, which
//! pushes back on the file owner.
//!
//! Bench-grade scope: no PAKE, approval, quota or `send_policy` checks yet.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use dashmap::DashMap;
use qqs_protocol::{
    ControlMessage, DataChunk, ErrorCode, ErrorMsg, FileAnnounceAck, FileId, Frame, Message,
    MsgType, PeerJoined, PeerLeft, PeerLeftReason, Role,
};
use tokio::sync::{mpsc, oneshot};

use crate::outbound::{Outbound, PushError};
use crate::stats::Stats;

/// Commands queued to a room actor. Bounded so a paused actor pushes back.
const ROOM_CHANNEL: usize = 64;

#[derive(Debug, Clone, Copy)]
pub struct RoomConfig {
    /// How long one subscriber may hold back the file owner (while others keep
    /// up) before it is marked lagging. The debt decays at [`HOLD_DECAY`].
    pub lag_timeout: Duration,
}

/// Fraction of wall time by which a subscriber's hold debt is forgiven: a
/// subscriber may stall the owner for at most ~10% of the time on average.
const HOLD_DECAY: f64 = 0.1;

#[derive(Debug)]
pub enum RoomCmd {
    Join {
        role: Role,
        device_name: String,
        out: Outbound,
        reply: oneshot::Sender<Option<u32>>,
    },
    Frame {
        from: u32,
        frame: Frame,
    },
    Leave {
        peer: u32,
    },
}

#[derive(Debug, Clone)]
pub struct RoomHandle(mpsc::Sender<RoomCmd>);

impl RoomHandle {
    pub async fn send(&self, cmd: RoomCmd) -> bool {
        self.0.send(cmd).await.is_ok()
    }
}

/// `room_code → handle` lookup. Holds no room state.
#[derive(Debug, Clone)]
pub struct Registry {
    rooms: Arc<DashMap<String, RoomHandle>>,
    config: RoomConfig,
    stats: Arc<Stats>,
}

impl Registry {
    #[must_use]
    pub fn new(config: RoomConfig, stats: Arc<Stats>) -> Self {
        Self {
            rooms: Arc::new(DashMap::new()),
            config,
            stats,
        }
    }

    /// The host creates the room; members join an existing one.
    #[must_use]
    pub fn get_or_create(&self, code: &str, role: Role) -> Option<RoomHandle> {
        if let Some(h) = self.rooms.get(code) {
            return Some(h.clone());
        }
        if role != Role::Host {
            return None;
        }
        let entry = self.rooms.entry(code.to_owned()).or_insert_with(|| {
            let (tx, rx) = mpsc::channel(ROOM_CHANNEL);
            let actor = RoomActor::new(code.to_owned(), self.config, self.stats.clone());
            let rooms = self.rooms.clone();
            let code = code.to_owned();
            tokio::spawn(async move {
                actor.run(rx).await;
                rooms.remove(&code);
            });
            RoomHandle(tx)
        });
        Some(entry.clone())
    }
}

#[derive(Debug)]
struct Peer {
    role: Role,
    out: Outbound,
    lagging: bool,
    /// Time this peer has made the file owner wait, decaying over time.
    hold_debt: Duration,
    hold_updated: Instant,
}

impl Peer {
    fn new(role: Role, out: Outbound) -> Self {
        Self {
            role,
            out,
            lagging: false,
            hold_debt: Duration::ZERO,
            hold_updated: Instant::now(),
        }
    }

    /// Current debt after decay.
    fn debt(&mut self, now: Instant) -> Duration {
        let forgiven = now.duration_since(self.hold_updated).mul_f64(HOLD_DECAY);
        self.hold_debt = self.hold_debt.saturating_sub(forgiven);
        self.hold_updated = now;
        self.hold_debt
    }
}

#[derive(Debug)]
struct FileEntry {
    owner: u32,
    total_chunks: u32,
    subscribers: Vec<u32>,
}

#[derive(Debug)]
struct RoomActor {
    code: String,
    config: RoomConfig,
    stats: Arc<Stats>,
    peers: HashMap<u32, Peer>,
    files: HashMap<FileId, FileEntry>,
    next_peer: u32,
}

impl RoomActor {
    fn new(code: String, config: RoomConfig, stats: Arc<Stats>) -> Self {
        Self {
            code,
            config,
            stats,
            peers: HashMap::new(),
            files: HashMap::new(),
            next_peer: 1,
        }
    }

    async fn run(mut self, mut rx: mpsc::Receiver<RoomCmd>) {
        while let Some(cmd) = rx.recv().await {
            match cmd {
                RoomCmd::Join {
                    role,
                    device_name,
                    out,
                    reply,
                } => {
                    let _ = reply.send(self.join(role, device_name, out));
                }
                RoomCmd::Frame { from, frame } => self.on_frame(from, frame).await,
                RoomCmd::Leave { peer } => {
                    if self.leave(peer) {
                        break;
                    }
                }
            }
        }
        tracing::debug!(room = %self.code, "room closed");
    }

    fn join(&mut self, role: Role, device_name: String, out: Outbound) -> Option<u32> {
        if role == Role::Host && self.peers.values().any(|p| p.role == Role::Host) {
            return None;
        }
        let peer_id = if role == Role::Host {
            1
        } else {
            self.next_peer.max(2)
        };
        self.next_peer = peer_id + 1;
        self.peers.insert(peer_id, Peer::new(role, out));
        if role == Role::Member {
            let msg = ControlMessage::PeerJoined(PeerJoined {
                peer_id,
                device_name,
                invite_id: None,
                reconnect: false,
            });
            self.send_control(1, &Frame::control(peer_id, &msg));
        }
        Some(peer_id)
    }

    /// Returns `true` when the room is empty and the actor should stop.
    fn leave(&mut self, peer: u32) -> bool {
        self.peers.remove(&peer);
        self.files.retain(|_, f| f.owner != peer);
        for f in self.files.values_mut() {
            f.subscribers.retain(|&s| s != peer);
        }
        let msg = ControlMessage::PeerLeft(PeerLeft {
            peer_id: peer,
            reason: PeerLeftReason::Left,
            grace_seconds: 0,
        });
        let frame = Frame::control(0, &msg);
        let others: Vec<u32> = self.peers.keys().copied().collect();
        for p in others {
            self.send_control(p, &frame);
        }
        self.peers.is_empty()
    }

    async fn on_frame(&mut self, from: u32, frame: Frame) {
        match frame.msg_type {
            MsgType::DataChunk => self.on_data_chunk(from, frame).await,
            MsgType::FileAnnounce => self.on_announce(from, &frame),
            MsgType::KeyWrap => self.on_key_wrap(from, frame),
            MsgType::FileDone if frame.peer_id == 0 => {
                let Ok(Message::FileDone(done)) = frame.message() else {
                    return;
                };
                let subs = self.subscribers(done.file_id);
                let out = frame.with_peer_id(from);
                for s in subs {
                    self.send_control(s, &out);
                }
            }
            // Everything else is addressed: forward with the source as peer_id.
            _ if frame.peer_id != 0 => {
                let to = frame.peer_id;
                self.send_control(to, &frame.with_peer_id(from));
            }
            _ => {}
        }
    }

    fn on_announce(&mut self, from: u32, frame: &Frame) {
        let Ok(Message::Control(ControlMessage::FileAnnounce(a))) = frame.message() else {
            self.send_error(from, ErrorCode::ProtocolViolation, "bad FILE_ANNOUNCE");
            return;
        };
        self.files.insert(
            a.file_id,
            FileEntry {
                owner: from,
                total_chunks: a.total_chunks,
                subscribers: Vec::new(),
            },
        );
        let ack = ControlMessage::FileAnnounceAck(FileAnnounceAck {
            file_id: a.file_id,
            ok: true,
            code: None,
            message: None,
        });
        self.send_control(from, &Frame::control(0, &ack));
    }

    fn on_key_wrap(&mut self, from: u32, frame: Frame) {
        let Ok(Message::KeyWrap(k)) = frame.message() else {
            return;
        };
        let to = frame.peer_id;
        let Some(file) = self.files.get_mut(&k.file_id) else {
            return;
        };
        if file.owner != from || !self.peers.contains_key(&to) {
            return;
        }
        if !file.subscribers.contains(&to) {
            file.subscribers.push(to);
        }
        self.send_control(to, &frame.with_peer_id(from));
    }

    async fn on_data_chunk(&mut self, from: u32, frame: Frame) {
        let Ok(chunk) = DataChunk::decode(&frame.payload) else {
            return;
        };
        let Some(file) = self.files.get(&chunk.file_id) else {
            return;
        };
        if file.owner != from || chunk.chunk_index >= file.total_chunks {
            return;
        }
        // Rewrite destination → source once; every subscriber shares these bytes.
        let wire = frame.with_peer_id(from).to_bytes();
        let targets: Vec<u32> = match frame.peer_id {
            0 => file.subscribers.clone(),
            to if file.subscribers.contains(&to) => vec![to],
            _ => return,
        };
        self.fan_out(targets, wire).await;
    }

    /// Fan-out policy (docs/design/04-transfer-and-resume.md, "Backpressure"):
    /// 1. Queue to every subscriber with room; lagging ones are skipped until
    ///    their queue is below half full.
    /// 2. If nobody could take the chunk, everyone is slow: wait (plain
    ///    backpressure on the owner), never mark anyone lagging.
    /// 3. Otherwise wait for each full subscriber only while its hold debt is
    ///    below `lag_timeout`; past that, mark it lagging and skip it.
    async fn fan_out(&mut self, targets: Vec<u32>, wire: Bytes) {
        let len = wire.len();
        let mut blocked = Vec::new();
        let mut delivered = false;
        for to in targets {
            let Some(peer) = self.peers.get_mut(&to) else {
                continue;
            };
            if peer.lagging {
                if peer.out.queued_bytes() > peer.out.limit() / 2 {
                    self.stats.add_skipped(len);
                    continue;
                }
                peer.lagging = false;
            }
            match peer.out.try_push_data(wire.clone()) {
                Ok(()) => {
                    delivered = true;
                    self.stats.add_out(len);
                }
                Err(PushError::Full) => blocked.push(to),
                Err(PushError::Closed) => {}
            }
        }
        let lag_timeout = self.config.lag_timeout;
        for to in blocked {
            let Some(peer) = self.peers.get_mut(&to) else {
                continue;
            };
            let out = peer.out.clone();
            if !delivered {
                // Everyone is slow: wait as long as the peer is connected.
                while !out.is_closed() {
                    if out.wait_for_room(len, lag_timeout).await
                        && out.try_push_data(wire.clone()).is_ok()
                    {
                        self.stats.add_out(len);
                        break;
                    }
                }
                continue;
            }
            let start = Instant::now();
            let budget = lag_timeout.saturating_sub(peer.debt(start));
            let pushed = !budget.is_zero()
                && out.wait_for_room(len, budget).await
                && out.try_push_data(wire.clone()).is_ok();
            let Some(peer) = self.peers.get_mut(&to) else {
                continue;
            };
            let now = Instant::now();
            peer.debt(now);
            peer.hold_debt += now.duration_since(start);
            if pushed {
                self.stats.add_out(len);
            } else {
                peer.lagging = true;
                self.stats.add_skipped(len);
                tracing::debug!(room = %self.code, peer = to, "subscriber lagging");
            }
        }
    }

    fn subscribers(&self, file_id: FileId) -> Vec<u32> {
        self.files
            .get(&file_id)
            .map(|f| f.subscribers.clone())
            .unwrap_or_default()
    }

    fn send_control(&self, to: u32, frame: &Frame) {
        if let Some(p) = self.peers.get(&to) {
            let bytes = frame.to_bytes();
            let len = bytes.len();
            if p.out.push_control(bytes).is_ok() {
                self.stats.add_out(len);
            }
        }
    }

    fn send_error(&self, to: u32, code: ErrorCode, message: &str) {
        let msg = ControlMessage::Error(ErrorMsg {
            code,
            message: message.to_owned(),
            file_id: None,
            retry_after: None,
        });
        self.send_control(to, &Frame::control(0, &msg));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use bytes::BytesMut;
    use qqs_protocol::{FileAnnounce, KeyWrap, TAG_LEN, WrapAlg};

    use super::*;
    use crate::outbound::{self, OutboundRx, Outgoing};

    const CHUNK: u32 = 1024;
    const CHUNKS: u32 = 40;
    const FILE: FileId = FileId([9; 16]);

    /// Room with a host and `drain_ms.len()` members; member `i` takes one
    /// frame every `drain_ms[i]` ms (0 = as fast as possible).
    async fn room(drain_ms: &[u64]) -> (RoomActor, Arc<Stats>, Vec<tokio::task::JoinHandle<u32>>) {
        let stats = Arc::new(Stats::default());
        let config = RoomConfig {
            lag_timeout: Duration::from_millis(200),
        };
        let mut actor = RoomActor::new("t".into(), config, stats.clone());
        let limit = 4 * (CHUNK as usize + 64);
        let (host_out, _host_rx) = outbound::channel(limit);
        std::mem::forget(_host_rx);
        actor.join(Role::Host, "h".into(), host_out);
        let mut drains = Vec::new();
        let mut members = Vec::new();
        for &ms in drain_ms {
            let (out, rx) = outbound::channel(limit);
            members.push(actor.join(Role::Member, "m".into(), out).unwrap());
            drains.push(tokio::spawn(drain(rx, ms)));
        }
        let announce = ControlMessage::FileAnnounce(FileAnnounce {
            file_id: FILE,
            size: u64::from(CHUNK * CHUNKS),
            chunk_size: CHUNK,
            total_chunks: CHUNKS,
            targets: members.clone(),
        });
        actor.on_frame(1, Frame::control(0, &announce)).await;
        for m in members {
            let mut buf = BytesMut::new();
            KeyWrap {
                file_id: FILE,
                wrap_alg: WrapAlg::PairKey,
                sealed: Bytes::from(vec![0; 60]),
            }
            .encode(&mut buf);
            actor
                .on_frame(1, Frame::new(MsgType::KeyWrap, m, buf.freeze()))
                .await;
        }
        (actor, stats, drains)
    }

    /// Counts data frames until the queue closes.
    async fn drain(mut rx: OutboundRx, ms: u64) -> u32 {
        let mut n = 0;
        while let Some(item) = rx.next().await {
            if let Outgoing::Data(b) = item {
                n += 1;
                rx.written(b.len());
                if ms > 0 {
                    tokio::time::sleep(Duration::from_millis(ms)).await;
                }
            }
        }
        n
    }

    async fn send_file(actor: &mut RoomActor) -> Duration {
        let t0 = Instant::now();
        let sealed = Bytes::from(vec![0; CHUNK as usize + TAG_LEN]);
        for i in 0..CHUNKS {
            let chunk = DataChunk {
                file_id: FILE,
                chunk_index: i,
                sealed: sealed.clone(),
            };
            actor.on_frame(1, Frame::data_chunk(0, &chunk)).await;
        }
        t0.elapsed()
    }

    fn skipped(stats: &Stats) -> u64 {
        stats.snapshot()["bytes_skipped"].as_u64().unwrap()
    }

    #[tokio::test]
    async fn slow_subscriber_cannot_hold_back_a_fast_one() {
        // 40 chunks at 50 ms each would hold the host for ~2 s.
        let (mut actor, stats, drains) = room(&[0, 50]).await;
        let elapsed = send_file(&mut actor).await;
        assert!(
            elapsed < Duration::from_millis(800),
            "host held back for {elapsed:?}"
        );
        assert!(
            skipped(&stats) > 0,
            "slow subscriber was never marked lagging"
        );
        drop(actor);
        let fast = drains.into_iter().next().unwrap().await.unwrap();
        assert_eq!(fast, CHUNKS);
    }

    #[tokio::test]
    async fn lone_slow_subscriber_gets_plain_backpressure() {
        let (mut actor, stats, drains) = room(&[20]).await;
        send_file(&mut actor).await;
        assert_eq!(skipped(&stats), 0);
        drop(actor);
        let got = drains.into_iter().next().unwrap().await.unwrap();
        assert_eq!(got, CHUNKS);
    }
}
