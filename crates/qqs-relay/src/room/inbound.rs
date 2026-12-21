//! Byte budget for `DATA_CHUNK` frames on their way into a room actor
//! (`capacity.per_room_inbound`).
//!
//! A paced or held-back actor stops reading commands. Without this budget the
//! owner's chunks would pile up in the command channel, bounded only by frame
//! count and missing from the `capacity.global_buffer` gauge.

use std::sync::Arc;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::outbound::BufferGauge;

#[derive(Debug)]
pub struct InboundBudget {
    permits: Arc<Semaphore>,
    limit: u32,
    gauge: Arc<BufferGauge>,
}

/// Room taken by one chunk until the actor is done with it.
#[derive(Debug)]
pub struct Held {
    _permit: OwnedSemaphorePermit,
    len: usize,
    gauge: Arc<BufferGauge>,
}

impl InboundBudget {
    #[must_use]
    pub fn new(limit: u32, gauge: Arc<BufferGauge>) -> Self {
        Self {
            permits: Arc::new(Semaphore::new(limit as usize)),
            limit,
            gauge,
        }
    }

    /// Waits until `len` more bytes fit. A frame larger than the whole budget
    /// waits for an empty budget instead of forever. `None` only if the
    /// budget was closed, which nothing does.
    pub async fn hold(&self, len: usize) -> Option<Held> {
        let wanted = u32::try_from(len).unwrap_or(u32::MAX).min(self.limit);
        let permit = self.permits.clone().acquire_many_owned(wanted).await.ok()?;
        self.gauge.add(len);
        Some(Held {
            _permit: permit,
            len,
            gauge: self.gauge.clone(),
        })
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.gauge.sub(self.len);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn budget(limit: u32) -> (InboundBudget, Arc<BufferGauge>) {
        let gauge = Arc::new(BufferGauge::default());
        (InboundBudget::new(limit, gauge.clone()), gauge)
    }

    #[tokio::test]
    async fn held_bytes_count_in_the_gauge_until_dropped() {
        let (budget, gauge) = budget(100);
        let a = budget.hold(60).await.expect("open");
        let b = budget.hold(40).await.expect("open");
        assert_eq!(gauge.bytes(), 100);
        drop(a);
        assert_eq!(gauge.bytes(), 40);
        drop(b);
        assert_eq!(gauge.bytes(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn a_full_budget_waits_for_room() {
        let (budget, _) = budget(100);
        let first = budget.hold(80).await.expect("open");
        let waiting = tokio::time::timeout(Duration::from_secs(1), budget.hold(40)).await;
        assert!(waiting.is_err(), "40 more bytes do not fit");
        drop(first);
        let _second = budget.hold(40).await.expect("open");
    }

    #[tokio::test]
    async fn an_oversized_frame_fits_into_an_empty_budget() {
        let (budget, gauge) = budget(100);
        let held = budget.hold(250).await.expect("open");
        assert_eq!(gauge.bytes(), 250, "the gauge counts real bytes");
        drop(held);
        assert_eq!(gauge.bytes(), 0);
    }
}
