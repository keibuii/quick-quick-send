//! A chunk that some full subscribers have not taken yet. The actor goes on
//! handling commands; its loop wakes the delivery when one of them has room,
//! closes, or a deadline passes (ADR-0010). Later chunks wait behind it, so
//! the owner is held back exactly as before.

use std::future::Future;

use bytes::Bytes;
use futures_util::future::select_all;
use qqs_protocol::FileId;
use tokio::time::Instant;

use super::RoomActor;
use crate::outbound::{Outbound, PushError};
use crate::room::Held;

/// One full subscriber the chunk waits for, until `deadline`.
#[derive(Debug)]
pub(super) struct Wait {
    peer: u32,
    deadline: Instant,
    /// Others took the chunk: past the deadline the peer is lagging. Else
    /// everyone is slow: past the deadline the peer is stuck and dropped.
    lag: bool,
}

impl Wait {
    pub(super) fn lag(peer: u32, deadline: Instant) -> Self {
        Self {
            peer,
            deadline,
            lag: true,
        }
    }

    pub(super) fn stall(peer: u32, deadline: Instant) -> Self {
        Self {
            peer,
            deadline,
            lag: false,
        }
    }
}

#[derive(Debug)]
pub(super) struct Delivery {
    from: u32,
    file_id: FileId,
    wire: Bytes,
    /// Subscribers that took the chunk so far.
    delivered: u64,
    waits: Vec<Wait>,
    started: std::time::Instant,
    _held: Option<Held>,
}

impl Delivery {
    pub(super) fn new(
        from: u32,
        file_id: FileId,
        wire: Bytes,
        delivered: u64,
        waits: Vec<Wait>,
        held: Option<Held>,
    ) -> Self {
        Self {
            from,
            file_id,
            wire,
            delivered,
            waits,
            started: std::time::Instant::now(),
            _held: held,
        }
    }

    pub(super) fn from(&self) -> u32 {
        self.from
    }
}

/// Waits for `wait`, or forever without one.
pub(super) async fn when_some(wait: Option<impl Future<Output = ()>>) {
    match wait {
        Some(wait) => wait.await,
        None => std::future::pending().await,
    }
}

enum Settled {
    Taken,
    Waiting,
    Done,
}

impl RoomActor {
    /// Resolves once a waited-for subscriber may have room, or the first
    /// deadline passes; `None` when no chunk waits.
    pub(super) fn delivery_wait(&self) -> Option<impl Future<Output = ()> + 'static> {
        let delivery = self.delivery.as_ref()?;
        let len = delivery.wire.len();
        let first = delivery.waits.iter().map(|w| w.deadline).min()?;
        let left = first.saturating_duration_since(Instant::now());
        let outs: Vec<Outbound> = delivery
            .waits
            .iter()
            .filter_map(|w| self.peers.get(&w.peer))
            .map(|p| p.out.clone())
            .collect();
        Some(async move {
            if !outs.is_empty() {
                select_all(outs.iter().map(|o| Box::pin(o.wait_for_room(len, left)))).await;
            }
        })
    }

    /// After any event: the waiting chunk may go on (a subscriber took
    /// data, left or was kicked, a deadline passed), then those behind it.
    pub(super) fn go_on_sending(&mut self) {
        if let Some(delivery) = self.delivery.take() {
            self.continue_delivery(delivery);
        }
        self.release_paced();
    }

    /// Pushes to every waited-for subscriber with room now and settles the
    /// waits whose time is up; finishes once none is left.
    pub(super) fn continue_delivery(&mut self, mut delivery: Delivery) {
        if !self.file_is_live(delivery.file_id) {
            return;
        }
        let now = Instant::now();
        for wait in std::mem::take(&mut delivery.waits) {
            match self.settle(&delivery, &wait, now) {
                Settled::Taken => delivery.delivered += 1,
                Settled::Waiting => delivery.waits.push(wait),
                Settled::Done => {}
            }
        }
        if delivery.waits.is_empty() {
            self.finish_delivery(&delivery);
        } else {
            self.delivery = Some(delivery);
        }
    }

    fn settle(&mut self, delivery: &Delivery, wait: &Wait, now: Instant) -> Settled {
        let len = delivery.wire.len();
        let Some(peer) = self.peers.get_mut(&wait.peer) else {
            return Settled::Done;
        };
        let taken = match peer.out.try_push_data(delivery.wire.clone()) {
            Ok(()) => true,
            Err(PushError::Closed) => return Settled::Done,
            Err(PushError::Full) if now < wait.deadline => return Settled::Waiting,
            Err(PushError::Full) => false,
        };
        if wait.lag {
            let held_for = delivery.started.elapsed();
            peer.flow.debt(std::time::Instant::now());
            peer.flow.hold_debt += held_for;
        }
        if taken {
            self.stats.add_out(len);
            return Settled::Taken;
        }
        if wait.lag {
            self.mark_lagging(wait.peer, len);
        } else {
            tracing::info!(
                room = self.log_id,
                peer = wait.peer,
                "receiver stalled, disconnecting"
            );
            peer.out.close();
        }
        Settled::Done
    }

    fn finish_delivery(&mut self, delivery: &Delivery) {
        let sent_bytes = delivery.delivered * delivery.wire.len() as u64;
        if let Err(overrun) = self.charge_egress(delivery.from, sent_bytes) {
            self.stop_file(delivery.file_id, overrun);
        }
    }

    /// The file still takes data: it was not stopped, cancelled or removed.
    fn file_is_live(&self, file_id: FileId) -> bool {
        self.files.get(&file_id).is_some_and(|f| !f.halted)
    }
}
