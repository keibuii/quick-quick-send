//! Fan-out of `DATA_CHUNK` to subscribers and the lagging policy
//! (docs/design/04-transfer-and-resume.md, backpressure).

use std::time::{Duration, Instant};

use bytes::Bytes;
use qqs_protocol::Frame;

use super::RoomActor;
use crate::outbound::PushError;

/// Fraction of wall time by which a subscriber's hold debt is forgiven: a
/// subscriber may stall the owner for at most ~10% of the time on average.
const HOLD_DECAY: f64 = 0.1;

/// Per-subscriber fan-out state.
#[derive(Debug)]
pub(super) struct Flow {
    lagging: bool,
    /// Time this peer has made the file owner wait, decaying over time.
    hold_debt: Duration,
    hold_updated: Instant,
}

impl Default for Flow {
    fn default() -> Self {
        Self {
            lagging: false,
            hold_debt: Duration::ZERO,
            hold_updated: Instant::now(),
        }
    }
}

impl Flow {
    /// Current debt after decay.
    fn debt(&mut self, now: Instant) -> Duration {
        let forgiven = now.duration_since(self.hold_updated).mul_f64(HOLD_DECAY);
        self.hold_debt = self.hold_debt.saturating_sub(forgiven);
        self.hold_updated = now;
        self.hold_debt
    }
}

impl RoomActor {
    /// Checks the chunk and the room's quotas around fanning it out.
    pub(super) async fn on_data_chunk(&mut self, from: u32, frame: Frame) {
        let route = match self.chunk_route(from, &frame) {
            Ok(route) => route,
            Err(refusal) => return self.refuse(from, refusal),
        };
        if route.receivers.is_empty() {
            return;
        }
        if let Err(overrun) = self.charge_upload(route.data_len) {
            return self.stop_file(route.file_id, overrun);
        }
        // Rewrite destination → source once; every subscriber shares these bytes.
        let wire = frame.with_peer_id(from).to_bytes();
        self.pace(wire.len() as u64 * route.receivers.len() as u64)
            .await;
        let sent_bytes = self.fan_out(route.receivers, wire).await;
        if let Err(overrun) = self.charge_egress(from, sent_bytes) {
            self.stop_file(route.file_id, overrun);
        }
    }

    /// Fan-out policy (docs/design/04-transfer-and-resume.md, backpressure):
    /// 1. Queue to every subscriber with room; lagging ones are skipped until
    ///    their queue is below half full, unless the chunk is for them alone
    ///    (a resend after `RESUME_REQUEST`), which nobody else is waiting on.
    /// 2. If nobody could take the chunk, everyone is slow: wait (plain
    ///    backpressure on the owner), never mark anyone lagging.
    /// 3. Otherwise wait for each full subscriber only while its hold debt is
    ///    below `lag_timeout`; past that, mark it lagging and skip it.
    ///
    /// Returns the bytes queued in total.
    async fn fan_out(&mut self, targets: Vec<u32>, wire: Bytes) -> u64 {
        let (mut delivered, blocked) = self.queue_where_room(&targets, &wire);
        let anyone_took_it = delivered > 0;
        for to in blocked {
            let taken = if anyone_took_it {
                self.wait_or_mark_lagging(to, &wire).await
            } else {
                self.wait_until_taken(to, &wire).await
            };
            delivered += u64::from(taken);
        }
        delivered * wire.len() as u64
    }

    /// Step 1. Returns how many took the chunk, and who was full.
    fn queue_where_room(&mut self, targets: &[u32], wire: &Bytes) -> (u64, Vec<u32>) {
        let len = wire.len();
        let mut delivered = 0;
        let mut blocked = Vec::new();
        let shared = targets.len() > 1;
        for &to in targets {
            let Some(peer) = self.peers.get_mut(&to) else {
                continue;
            };
            if peer.flow.lagging && shared {
                if peer.out.queued_bytes() > peer.out.limit() / 2 {
                    self.stats.add_skipped(len);
                    continue;
                }
                peer.flow.lagging = false;
            }
            match peer.out.try_push_data(wire.clone()) {
                Ok(()) => {
                    delivered += 1;
                    self.stats.add_out(len);
                }
                Err(PushError::Full) => blocked.push(to),
                Err(PushError::Closed) => {}
            }
        }
        (delivered, blocked)
    }

    /// Step 2. Everyone is slow: wait while the peer stays connected, up to
    /// `stall_timeout`. A peer that takes nothing for that long is stuck (a
    /// socket that never reports close, or a client that stopped reading), and
    /// the room must not stop for it: its connection is closed, and it may
    /// reconnect and resume.
    async fn wait_until_taken(&self, to: u32, wire: &Bytes) -> bool {
        let Some(out) = self.peers.get(&to).map(|p| p.out.clone()) else {
            return false;
        };
        let deadline = tokio::time::Instant::now() + self.config.stall_timeout;
        while !out.is_closed() {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            if left.is_zero() {
                tracing::info!(room = %self.code, peer = to, "receiver stalled, disconnecting");
                out.close();
                break;
            }
            if out.wait_for_room(wire.len(), left).await && out.try_push_data(wire.clone()).is_ok()
            {
                self.stats.add_out(wire.len());
                return true;
            }
        }
        false
    }

    /// Step 3. Others keep up: wait only within this peer's hold budget.
    async fn wait_or_mark_lagging(&mut self, to: u32, wire: &Bytes) -> bool {
        let start = Instant::now();
        let Some(peer) = self.peers.get_mut(&to) else {
            return false;
        };
        let out = peer.out.clone();
        let budget = self
            .config
            .lag_timeout
            .saturating_sub(peer.flow.debt(start));
        let pushed = !budget.is_zero()
            && out.wait_for_room(wire.len(), budget).await
            && out.try_push_data(wire.clone()).is_ok();
        let Some(peer) = self.peers.get_mut(&to) else {
            return pushed;
        };
        let now = Instant::now();
        peer.flow.debt(now);
        peer.flow.hold_debt += now.duration_since(start);
        if pushed {
            self.stats.add_out(wire.len());
        } else {
            peer.flow.lagging = true;
            self.stats.add_skipped(wire.len());
            tracing::debug!(room = %self.code, peer = to, "subscriber lagging");
        }
        pushed
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Instant;

    use bytes::BytesMut;
    use qqs_protocol::{
        ControlMessage, DataChunk, FileAnnounce, FileId, KeyWrap, MsgType, Role, TAG_LEN, WrapAlg,
    };

    use super::super::tests::{approve, request};
    use super::*;
    use crate::outbound::{self, OutboundRx, Outgoing};
    use crate::quota::Quotas;
    use crate::room::{RoomConfig, RoomInit};
    use crate::stats::Stats;

    const CHUNK: u32 = 1024;
    const CHUNKS: u32 = 40;
    const FILE: FileId = FileId([9; 16]);

    /// Room with a host and `drain_ms.len()` members; member `i` takes one
    /// frame every `drain_ms[i]` ms (0 = as fast as possible).
    async fn room(drain_ms: &[u64]) -> (RoomActor, Arc<Stats>, Vec<tokio::task::JoinHandle<u32>>) {
        let stats = Arc::new(Stats::default());
        let config = RoomConfig::for_tests();
        let quotas = Quotas::unlimited();
        let init = RoomInit::open();
        let mut actor = RoomActor::new("t".into(), config, stats.clone(), quotas, init);
        let limit = 4 * (CHUNK as usize + 64);
        let (host_out, _host_rx) = outbound::channel(limit);
        std::mem::forget(_host_rx);
        actor
            .join(request(Role::Host), host_out)
            .expect("host joins");
        let mut drains = Vec::new();
        let mut members = Vec::new();
        for &ms in drain_ms {
            let (out, rx) = outbound::channel(limit);
            let joined = actor
                .join(request(Role::Member), out)
                .expect("member joins");
            approve(&mut actor, joined.peer_id, true).await;
            members.push(joined.peer_id);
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
        stats.totals().bytes_skipped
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
    async fn resends_to_a_lagging_subscriber_are_never_skipped() {
        let (mut actor, stats, _drains) = room(&[0, 50]).await;
        send_file(&mut actor).await;
        let skipped_live = skipped(&stats);
        assert!(skipped_live > 0, "slow subscriber was never marked lagging");
        let sealed = Bytes::from(vec![0; CHUNK as usize + TAG_LEN]);
        for i in 0..4 {
            let chunk = DataChunk {
                file_id: FILE,
                chunk_index: i,
                sealed: sealed.clone(),
            };
            actor.on_frame(1, Frame::data_chunk(3, &chunk)).await;
        }
        assert_eq!(skipped(&stats), skipped_live, "a resend was skipped");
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
