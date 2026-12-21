//! How long a room actor has been on its current command, for the
//! healthcheck (docs/design/08-deployment.md, monitoring).
//!
//! An actor waiting for a command is never stuck: tokio wakes it when one
//! arrives, and if tokio cannot, the healthcheck task stops too and its pings
//! stop. So only time spent inside a command counts.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tokio::time::Instant;

#[derive(Debug)]
pub struct Heartbeat {
    born: Instant,
    /// Milliseconds from `born` to the start of the current command, plus
    /// one; 0 while the actor waits for a command.
    busy_since: AtomicU64,
}

impl Heartbeat {
    pub fn new() -> Self {
        Self {
            born: Instant::now(),
            busy_since: AtomicU64::new(0),
        }
    }

    /// The actor starts on a command.
    pub fn busy(&self) {
        let since = u64::try_from(self.born.elapsed().as_millis()).unwrap_or(u64::MAX - 1);
        self.busy_since.store(since + 1, Ordering::Relaxed);
    }

    /// The actor finished its command. Not called when it panics, so a room
    /// that died mid-command stays busy and is reported.
    pub fn idle(&self) {
        self.busy_since.store(0, Ordering::Relaxed);
    }

    /// How long the current command has taken by `now`; `None` while idle.
    pub fn busy_for(&self, now: Instant) -> Option<Duration> {
        match self.busy_since.load(Ordering::Relaxed) {
            0 => None,
            since => {
                let start = self.born + Duration::from_millis(since - 1);
                Some(now.saturating_duration_since(start))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn only_time_inside_a_command_counts() {
        let beat = Heartbeat::new();
        tokio::time::advance(Duration::from_secs(3600)).await;
        assert_eq!(beat.busy_for(Instant::now()), None, "idle for an hour");

        beat.busy();
        tokio::time::advance(Duration::from_secs(5)).await;
        assert_eq!(beat.busy_for(Instant::now()), Some(Duration::from_secs(5)));

        beat.idle();
        assert_eq!(beat.busy_for(Instant::now()), None);
    }

    #[tokio::test(start_paused = true)]
    async fn a_command_started_at_birth_is_not_idle() {
        let beat = Heartbeat::new();
        beat.busy();
        assert_eq!(beat.busy_for(Instant::now()), Some(Duration::ZERO));
    }
}
