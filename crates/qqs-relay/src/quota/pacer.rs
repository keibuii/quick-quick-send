//! Egress pacing (docs/design/07-limits-and-quota.md, `[bandwidth]`): every
//! room that is sending data gets an equal share of `global_egress`, capped
//! at `room_egress_max`. A room over its rate holds its chunks back until
//! their turn, which pushes back on the file owner instead of dropping data.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// A room that sent nothing for this long no longer takes a share.
const IDLE_AFTER: Duration = Duration::from_secs(1);
/// Unused rate a room may save up while quiet, for short bursts.
const BURST: Duration = Duration::from_millis(50);

/// The relay-wide side: the rates and how many rooms share them.
#[derive(Debug)]
pub struct EgressPacer {
    global_bytes_per_sec: u64,
    room_max_bytes_per_sec: u64,
    active_rooms: AtomicUsize,
}

impl EgressPacer {
    #[must_use]
    pub fn new(global_bytes_per_sec: u64, room_max_bytes_per_sec: u64) -> Self {
        Self {
            global_bytes_per_sec,
            room_max_bytes_per_sec,
            active_rooms: AtomicUsize::new(0),
        }
    }

    /// Never waits, for the benchmark build.
    #[must_use]
    pub fn unlimited() -> Self {
        Self::new(u64::MAX, u64::MAX)
    }

    fn is_unlimited(&self) -> bool {
        self.global_bytes_per_sec == u64::MAX && self.room_max_bytes_per_sec == u64::MAX
    }

    /// One active room's rate, in bytes per second.
    fn share(&self) -> f64 {
        let active = self.active_rooms.load(Ordering::Relaxed).max(1) as u64;
        let fair = self.global_bytes_per_sec / active;
        fair.min(self.room_max_bytes_per_sec).max(1) as f64
    }
}

/// One room's token bucket. Credit may go negative: a fan-out larger than
/// the bucket is sent, then paid for by waiting.
#[derive(Debug)]
pub struct RoomPacer {
    shared: Arc<EgressPacer>,
    credit_bytes: f64,
    updated: Instant,
    /// Set while the room counts as active: when its last reserved bytes
    /// go out, which is later than `now` for chunks held back.
    last_sent: Option<Instant>,
}

impl RoomPacer {
    #[must_use]
    pub fn new(shared: Arc<EgressPacer>, now: Instant) -> Self {
        Self {
            shared,
            credit_bytes: 0.0,
            updated: now,
            last_sent: None,
        }
    }

    /// Charges `bytes` to be sent and says how long they must wait.
    pub fn reserve(&mut self, bytes: u64, now: Instant) -> Duration {
        if self.shared.is_unlimited() {
            return Duration::ZERO;
        }
        if self.last_sent.is_none() {
            self.shared.active_rooms.fetch_add(1, Ordering::Relaxed);
        }
        let rate = self.shared.share();
        let elapsed = now.saturating_duration_since(self.updated).as_secs_f64();
        let cap = rate * BURST.as_secs_f64();
        self.credit_bytes = (self.credit_bytes + elapsed * rate).min(cap) - bytes as f64;
        self.updated = now;
        let wait = if self.credit_bytes >= 0.0 {
            Duration::ZERO
        } else {
            Duration::from_secs_f64(-self.credit_bytes / rate)
        };
        self.last_sent = Some(now + wait);
        wait
    }

    /// When the room stops counting as active, if it is.
    #[must_use]
    pub fn idle_deadline(&self) -> Option<Instant> {
        self.last_sent.map(|sent| sent + IDLE_AFTER)
    }

    /// Gives the room's share back once it has been quiet long enough.
    pub fn expire(&mut self, now: Instant) {
        if self.idle_deadline().is_some_and(|deadline| deadline <= now) {
            self.deactivate();
        }
    }

    fn deactivate(&mut self) {
        if self.last_sent.take().is_some() {
            self.shared.active_rooms.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

impl Drop for RoomPacer {
    fn drop(&mut self) {
        self.deactivate();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1_000_000;

    /// Waits are computed in floating point: compare within a microsecond.
    fn assert_close(wait: Duration, millis: u64) {
        let expected = Duration::from_millis(millis);
        let gap = wait.abs_diff(expected);
        assert!(gap < Duration::from_micros(1), "{wait:?} vs {expected:?}");
    }

    fn pacer(global: u64, room_max: u64) -> Arc<EgressPacer> {
        Arc::new(EgressPacer::new(global, room_max))
    }

    #[test]
    fn a_room_alone_is_held_to_room_max() {
        let shared = pacer(50 * MB, 25 * MB);
        let start = Instant::now();
        let mut room = RoomPacer::new(shared, start);
        assert_close(room.reserve(5 * MB, start), 200);
        // After waiting, the next fan-out waits only for its own bytes.
        let later = start + Duration::from_millis(200);
        assert_close(room.reserve(5 * MB, later), 200);
    }

    #[test]
    fn active_rooms_share_the_global_rate() {
        let shared = pacer(50 * MB, 50 * MB);
        let start = Instant::now();
        let mut a = RoomPacer::new(shared.clone(), start);
        let mut b = RoomPacer::new(shared.clone(), start);
        a.reserve(0, start);
        assert_close(b.reserve(5 * MB, start), 200);
        drop(a);
        let mut c = RoomPacer::new(shared, start);
        assert_close(c.reserve(5 * MB, start), 200);
    }

    #[test]
    fn quiet_rooms_give_their_share_back() {
        let shared = pacer(50 * MB, 50 * MB);
        let start = Instant::now();
        let mut room = RoomPacer::new(shared.clone(), start);
        let sent = start + room.reserve(1, start);
        assert_eq!(shared.active_rooms.load(Ordering::Relaxed), 1);
        room.expire(sent + Duration::from_millis(999));
        assert_eq!(shared.active_rooms.load(Ordering::Relaxed), 1);
        room.expire(sent + IDLE_AFTER);
        assert_eq!(shared.active_rooms.load(Ordering::Relaxed), 0);
        assert_eq!(room.idle_deadline(), None);
    }

    #[test]
    fn a_room_with_chunks_held_back_keeps_its_share_until_they_go() {
        let shared = pacer(50 * MB, 50 * MB);
        let start = Instant::now();
        let mut room = RoomPacer::new(shared.clone(), start);
        let wait = room.reserve(100 * MB, start);
        assert_close(wait, 2000);
        room.expire(start + IDLE_AFTER);
        assert_eq!(shared.active_rooms.load(Ordering::Relaxed), 1);
        room.expire(start + wait + IDLE_AFTER);
        assert_eq!(shared.active_rooms.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn saved_credit_is_capped_to_a_short_burst() {
        let shared = pacer(10 * MB, 10 * MB);
        let start = Instant::now();
        let mut room = RoomPacer::new(shared, start);
        let after_a_minute = start + Duration::from_secs(60);
        // 50 ms at 10 MB/s is 0.5 MB of credit; 1.5 MB more takes 150 ms.
        assert_close(room.reserve(2 * MB, after_a_minute), 150);
    }

    #[test]
    fn unlimited_never_waits_or_counts() {
        let shared = Arc::new(EgressPacer::unlimited());
        let now = Instant::now();
        let mut room = RoomPacer::new(shared.clone(), now);
        assert_eq!(room.reserve(u64::MAX, now), Duration::ZERO);
        assert_eq!(shared.active_rooms.load(Ordering::Relaxed), 0);
    }
}
