//! What the relay can take on at once: `capacity.max_active_transfer_rooms`
//! rooms moving data, and `capacity.global_buffer` bytes queued to clients.
//! A room asks when it announces a file; transfers already running go on.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::outbound::BufferGauge;

#[derive(Debug)]
pub struct TransferCapacity {
    max_rooms: u32,
    active_rooms: AtomicU32,
    global_buffer: usize,
    buffered: Arc<BufferGauge>,
}

/// Why a room cannot start a transfer now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Busy {
    TooManyRooms,
    BufferFull,
}

/// Held by a room while it has a file being sent; dropping it frees the slot.
#[derive(Debug)]
pub struct TransferSlot {
    capacity: Arc<TransferCapacity>,
}

impl TransferCapacity {
    #[must_use]
    pub fn new(max_rooms: u32, global_buffer: usize) -> Self {
        Self {
            max_rooms,
            active_rooms: AtomicU32::new(0),
            global_buffer,
            buffered: Arc::default(),
        }
    }

    /// No limit at all, for the benchmark build.
    #[must_use]
    pub fn unlimited() -> Self {
        Self::new(u32::MAX, usize::MAX)
    }

    /// Every connection's outbound queue counts into this.
    #[must_use]
    pub fn gauge(&self) -> Arc<BufferGauge> {
        self.buffered.clone()
    }

    /// A slot for one more room moving data, if the relay has room for it.
    pub fn start(self: &Arc<Self>) -> Result<TransferSlot, Busy> {
        if self.buffered.bytes() >= self.global_buffer {
            return Err(Busy::BufferFull);
        }
        self.active_rooms
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n < self.max_rooms).then_some(n + 1)
            })
            .map_err(|_| Busy::TooManyRooms)?;
        Ok(TransferSlot {
            capacity: self.clone(),
        })
    }

    /// Rooms holding a slot.
    #[must_use]
    pub fn active_rooms(&self) -> u32 {
        self.active_rooms.load(Ordering::Acquire)
    }

    #[must_use]
    pub fn buffered_bytes(&self) -> usize {
        self.buffered.bytes()
    }
}

impl Drop for TransferSlot {
    fn drop(&mut self) {
        self.capacity.active_rooms.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outbound;

    #[test]
    fn rooms_moving_data_are_capped() {
        let capacity = Arc::new(TransferCapacity::new(2, usize::MAX));
        let first = capacity.start().expect("first");
        let _second = capacity.start().expect("second");
        assert_eq!(capacity.start().err(), Some(Busy::TooManyRooms));
        assert_eq!(capacity.active_rooms(), 2);
        drop(first);
        assert!(capacity.start().is_ok(), "a finished room frees its slot");
    }

    #[test]
    fn a_full_buffer_refuses_new_transfers() {
        let capacity = Arc::new(TransferCapacity::new(10, 8));
        let (out, _rx) = outbound::channel_in(100, capacity.gauge());
        out.try_push_data(bytes::Bytes::from_static(&[0; 8]))
            .expect("fits");
        assert_eq!(capacity.start().err(), Some(Busy::BufferFull));
        assert_eq!(capacity.active_rooms(), 0);
    }
}
