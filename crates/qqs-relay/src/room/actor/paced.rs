//! Chunks waiting for the room's share of the egress rate. Pacing holds the
//! chunks back, never the actor: control frames are handled meanwhile. Each
//! chunk keeps its room in the inbound budget until it is fanned out, so the
//! owner is still pushed back and the bytes still count in `global_buffer`.
//!
//! The queue also holds chunks behind one that still waits for a full
//! subscriber (a [`Delivery`](super::delivery::Delivery)): they go in order.
//!
//! The one control frame kept in order is the owner's `FILE_DONE`: receivers
//! ask for what they lack shortly after it, which would resend chunks that
//! are only held back. A repeated one replaces the one that waits, so an
//! owner cannot fill the queue with them.

use std::collections::VecDeque;

use qqs_protocol::{FileId, Frame, HEADER_LEN, MsgType};
use tokio::time::Instant;

use super::RoomActor;
use super::files::ChunkRoute;
use crate::room::Held;

#[derive(Debug)]
struct Paced {
    from: u32,
    /// A `DATA_CHUNK`, or a `FILE_DONE` held behind its owner's chunks.
    frame: Frame,
    send_at: Instant,
    held: Option<Held>,
}

/// In arrival order; send times only grow, since each was reserved after
/// the one before it.
#[derive(Debug, Default)]
pub(super) struct PacedQueue(VecDeque<Paced>);

impl PacedQueue {
    /// When the first waiting chunk may go, pacing aside from any delivery.
    pub(super) fn next_due(&self) -> Option<Instant> {
        self.0.front().map(|c| c.send_at)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }

    /// When `from`'s last held-back frame goes, if it has any.
    fn last_from(&self, from: u32) -> Option<Instant> {
        self.0
            .iter()
            .rev()
            .find(|p| p.from == from)
            .map(|p| p.send_at)
    }

    /// Removes the `FILE_DONE` that waits for the same file and receivers.
    fn drop_file_done(&mut self, frame: &Frame) {
        self.0.retain(|p| {
            p.frame.msg_type != MsgType::FileDone
                || p.frame.peer_id != frame.peer_id
                || p.frame.payload.get(..FileId::LEN) != frame.payload.get(..FileId::LEN)
        });
    }

    fn pop_due(&mut self, now: Instant) -> Option<Paced> {
        if self.next_due()? <= now {
            self.0.pop_front()
        } else {
            None
        }
    }
}

impl RoomActor {
    /// Checks the chunk and charges its upload now; fans it out now if the
    /// room's rate allows and nothing waits before it, else queues it.
    pub(super) fn on_data_chunk(&mut self, from: u32, frame: Frame, held: Option<Held>) {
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
        let wire_len = (HEADER_LEN + frame.payload.len()) as u64;
        let now = Instant::now();
        let wait = self
            .pacer
            .reserve(wire_len * route.receivers.len() as u64, now.into_std());
        if wait.is_zero() && self.paced.is_empty() && self.delivery.is_none() {
            self.deliver(from, frame, route, held);
        } else {
            self.paced.0.push_back(Paced {
                from,
                frame,
                send_at: now + wait,
                held,
            });
        }
    }

    /// Passes `FILE_DONE` on once its owner's held-back chunks have gone.
    pub(super) fn on_file_done_in_order(&mut self, from: u32, frame: Frame) {
        let delivering = self.delivery.as_ref().is_some_and(|d| d.from() == from);
        let send_at = match self.paced.last_from(from) {
            Some(send_at) => send_at,
            None if delivering => Instant::now(),
            None => return self.on_file_done(from, &frame),
        };
        if let Err(refusal) = self.check_file_done(from, &frame) {
            return self.refuse(from, refusal);
        }
        self.paced.drop_file_done(&frame);
        self.paced.0.push_back(Paced {
            from,
            frame,
            send_at,
            held: None,
        });
    }

    /// Sends every held-back frame whose time has come, stopping at a chunk
    /// that waits for a full subscriber. A chunk's route is looked up again:
    /// the file may have stopped, or receivers left, meanwhile.
    pub(super) fn release_paced(&mut self) {
        while self.delivery.is_none()
            && let Some(paced) = self.paced.pop_due(Instant::now())
        {
            if paced.frame.msg_type == MsgType::FileDone {
                let before = self.usage.control_sent();
                self.on_file_done(paced.from, &paced.frame);
                self.charge_control(paced.from, before);
            } else if let Ok(route) = self.chunk_route(paced.from, &paced.frame)
                && !route.receivers.is_empty()
            {
                self.deliver(paced.from, paced.frame, route, paced.held);
            }
        }
    }

    fn deliver(&mut self, from: u32, frame: Frame, route: ChunkRoute, held: Option<Held>) {
        // Rewrite destination → source once; every subscriber shares these bytes.
        let wire = frame.with_peer_id(from).to_bytes();
        self.fan_out(from, route, wire, held);
    }
}
