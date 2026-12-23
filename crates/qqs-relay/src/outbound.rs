//! Per-peer outbound queue: a small priority channel for control frames and a
//! byte-bounded channel for `DATA_CHUNK` (docs/design/05-relay-server.md §4).
//!
//! The room actor pushes without awaiting network I/O; the connection's writer
//! task drains the queue onto the transport and reports progress.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use bytes::Bytes;
use tokio::sync::{Notify, mpsc};

/// Max queued control frames per peer; control traffic is tiny.
const CONTROL_CAPACITY: usize = 256;
/// Max queued control bytes per peer: several times the largest honest burst,
/// a full room's manifests sent again after a reconnect.
const CONTROL_LIMIT: usize = 1 << 20;
/// Frame-count bound for the data channel; the real bound is `limit` bytes.
const DATA_CAPACITY: usize = 4096;

/// Bytes queued across every connection sharing it, for
/// `capacity.global_buffer`.
#[derive(Debug, Default)]
pub struct BufferGauge(AtomicUsize);

impl BufferGauge {
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.0.load(Ordering::Acquire)
    }

    pub(crate) fn add(&self, len: usize) {
        self.0.fetch_add(len, Ordering::AcqRel);
    }

    pub(crate) fn sub(&self, len: usize) {
        self.0.fetch_sub(len, Ordering::AcqRel);
    }
}

/// Lets the room end a connection that other handles still keep alive.
#[derive(Debug, Default)]
struct Shutdown {
    requested: AtomicBool,
    notify: Notify,
}

impl Shutdown {
    fn request(&self) {
        self.requested.store(true, Ordering::Release);
        self.notify.notify_waiters();
    }

    fn is_requested(&self) -> bool {
        self.requested.load(Ordering::Acquire)
    }

    async fn requested(&self) {
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.is_requested() {
                return;
            }
            notified.await;
        }
    }
}

/// Sending half, held by the room actor and the connection's session.
#[derive(Debug, Clone)]
pub struct Outbound {
    control: mpsc::Sender<Bytes>,
    control_queued: Arc<AtomicUsize>,
    data: mpsc::Sender<Bytes>,
    queued: Arc<AtomicUsize>,
    gauge: Arc<BufferGauge>,
    drained: Arc<Notify>,
    shutdown: Arc<Shutdown>,
    limit: usize,
}

/// Receiving half, owned by the connection's writer task.
#[derive(Debug)]
pub struct OutboundRx {
    control: mpsc::Receiver<Bytes>,
    control_queued: Arc<AtomicUsize>,
    data: mpsc::Receiver<Bytes>,
    queued: Arc<AtomicUsize>,
    gauge: Arc<BufferGauge>,
    drained: Arc<Notify>,
    shutdown: Arc<Shutdown>,
}

/// A frame ready for the wire and which lane it belongs to.
#[derive(Debug)]
pub enum Outgoing {
    Control(Bytes),
    Data(Bytes),
}

#[derive(Debug, PartialEq, Eq)]
pub enum PushError {
    /// The byte budget is used up; retry after the writer drains.
    Full,
    /// The connection is gone.
    Closed,
}

/// Creates a queue holding at most `limit` bytes of data frames.
#[cfg(test)]
#[must_use]
pub fn channel(limit: usize) -> (Outbound, OutboundRx) {
    channel_in(limit, Arc::default())
}

/// Like [`channel`], with the queued bytes also counted in `gauge`.
#[must_use]
pub fn channel_in(limit: usize, gauge: Arc<BufferGauge>) -> (Outbound, OutboundRx) {
    let (control_tx, control_rx) = mpsc::channel(CONTROL_CAPACITY);
    let (data_tx, data_rx) = mpsc::channel(DATA_CAPACITY);
    let control_queued = Arc::new(AtomicUsize::new(0));
    let queued = Arc::new(AtomicUsize::new(0));
    let drained = Arc::new(Notify::new());
    let shutdown = Arc::new(Shutdown::default());
    (
        Outbound {
            control: control_tx,
            control_queued: control_queued.clone(),
            data: data_tx,
            queued: queued.clone(),
            gauge: gauge.clone(),
            drained: drained.clone(),
            shutdown: shutdown.clone(),
            limit,
        },
        OutboundRx {
            control: control_rx,
            control_queued,
            data: data_rx,
            queued,
            gauge,
            drained,
            shutdown,
        },
    )
}

impl Outbound {
    /// Queues a control frame. Control frames are never dropped for space;
    /// a full control lane means the peer is stuck and is reported as closed.
    pub fn push_control(&self, frame: Bytes) -> Result<(), PushError> {
        let len = frame.len();
        let queued = self.control_queued.fetch_add(len, Ordering::AcqRel);
        self.gauge.add(len);
        if queued + len <= CONTROL_LIMIT && self.control.try_send(frame).is_ok() {
            return Ok(());
        }
        self.control_queued.fetch_sub(len, Ordering::AcqRel);
        self.gauge.sub(len);
        Err(PushError::Closed)
    }

    /// Queues a data frame if it fits in the byte budget. An empty queue always
    /// accepts one frame so a frame larger than `limit` cannot block forever.
    ///
    /// A closed connection reports `Closed` even while its writer is stuck in a
    /// write: were it `Full`, the room would wait for a queue that never drains.
    pub fn try_push_data(&self, frame: Bytes) -> Result<(), PushError> {
        if self.is_closed() {
            return Err(PushError::Closed);
        }
        let len = frame.len();
        let queued = self.queued.load(Ordering::Acquire);
        if queued > 0 && queued + len > self.limit {
            return Err(PushError::Full);
        }
        self.queued.fetch_add(len, Ordering::AcqRel);
        self.gauge.add(len);
        self.data.try_send(frame).map_err(|e| {
            self.queued.fetch_sub(len, Ordering::AcqRel);
            self.gauge.sub(len);
            match e {
                mpsc::error::TrySendError::Full(_) => PushError::Full,
                mpsc::error::TrySendError::Closed(_) => PushError::Closed,
            }
        })
    }

    /// Bytes currently waiting for the writer.
    #[must_use]
    pub fn queued_bytes(&self) -> usize {
        self.queued.load(Ordering::Acquire)
    }

    #[must_use]
    pub fn limit(&self) -> usize {
        self.limit
    }

    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.data.is_closed() || self.shutdown.is_requested()
    }

    /// Ends the connection: the writer sends the control frames already
    /// queued (such as `ROOM_CLOSED`), drops queued data and stops.
    pub fn close(&self) {
        self.shutdown.request();
        // Wakes the room if it waits for room in this queue.
        self.drained.notify_waiters();
    }

    /// Resolves once [`close`](Self::close) was called on any handle.
    pub async fn closed(&self) {
        self.shutdown.requested().await;
    }

    /// Whether [`try_push_data`](Self::try_push_data) would take `len` bytes now.
    fn has_room(&self, len: usize) -> bool {
        let queued = self.queued_bytes();
        self.data.capacity() > 0 && (queued == 0 || queued + len <= self.limit)
    }

    /// Waits until `len` more bytes fit, the peer closes, or `timeout` passes.
    /// Returns `true` if there is room now.
    pub async fn wait_for_room(&self, len: usize, timeout: Duration) -> bool {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let notified = self.drained.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.is_closed() {
                return false;
            }
            if self.has_room(len) {
                return true;
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return false;
            }
        }
    }
}

impl OutboundRx {
    /// Next frame to write, control first. `None` once both lanes are closed,
    /// or once the connection was closed and no control frame is left.
    pub async fn next(&mut self) -> Option<Outgoing> {
        tokio::select! {
            biased;
            Some(c) = self.control.recv() => {
                self.control_taken(c.len());
                Some(Outgoing::Control(c))
            }
            () = self.shutdown.requested() => None,
            // `None` here means every sender is gone; queued control frames
            // were taken first, since `biased` polls the control lane first.
            data = self.data.recv() => data.map(Outgoing::Data),
        }
    }

    /// A control frame leaves the count when the writer takes it, so at most
    /// one frame per connection goes uncounted.
    fn control_taken(&self, len: usize) {
        self.control_queued.fetch_sub(len, Ordering::AcqRel);
        self.gauge.sub(len);
    }

    /// Call after a data frame of `len` bytes has been written.
    pub fn written(&self, len: usize) {
        self.queued.fetch_sub(len, Ordering::AcqRel);
        self.gauge.sub(len);
        self.drained.notify_waiters();
    }
}

/// Frames never written leave the gauge with the connection. Closing first
/// means nothing more gets in, so what is left can be counted exactly.
impl Drop for OutboundRx {
    fn drop(&mut self) {
        self.control.close();
        while let Ok(frame) = self.control.try_recv() {
            self.control_taken(frame.len());
        }
        self.data.close();
        while let Ok(frame) = self.data.try_recv() {
            self.queued.fetch_sub(frame.len(), Ordering::AcqRel);
            self.gauge.sub(frame.len());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn close_flushes_control_and_drops_data() {
        let (out, mut rx) = channel(1024);
        out.try_push_data(Bytes::from_static(b"data"))
            .expect("data fits");
        out.push_control(Bytes::from_static(b"bye"))
            .expect("control fits");
        out.close();
        assert!(out.is_closed());
        assert!(matches!(rx.next().await, Some(Outgoing::Control(b)) if b == "bye"));
        assert!(rx.next().await.is_none());
        out.closed().await;
    }

    #[tokio::test]
    async fn byte_budget_is_enforced_and_released() {
        let (out, mut rx) = channel(10);
        assert_eq!(out.try_push_data(Bytes::from_static(&[0; 6])), Ok(()));
        assert_eq!(
            out.try_push_data(Bytes::from_static(&[0; 6])),
            Err(PushError::Full)
        );
        let Some(Outgoing::Data(b)) = rx.next().await else {
            panic!("expected data")
        };
        rx.written(b.len());
        assert_eq!(out.try_push_data(Bytes::from_static(&[0; 6])), Ok(()));
    }

    #[tokio::test]
    async fn the_gauge_counts_queued_frames_until_written_or_dropped() {
        let gauge = Arc::new(BufferGauge::default());
        let (a, mut a_rx) = channel_in(100, gauge.clone());
        let (b, b_rx) = channel_in(100, gauge.clone());
        a.try_push_data(Bytes::from_static(&[0; 6])).unwrap();
        b.try_push_data(Bytes::from_static(&[0; 4])).unwrap();
        a.push_control(Bytes::from_static(b"ctl")).unwrap();
        assert_eq!(gauge.bytes(), 13);
        a_rx.next().await;
        assert_eq!(gauge.bytes(), 10, "the control frame was taken");
        let Some(Outgoing::Data(sent)) = a_rx.next().await else {
            panic!("expected data")
        };
        a_rx.written(sent.len());
        assert_eq!(gauge.bytes(), 4);
        drop(b_rx);
        assert_eq!(gauge.bytes(), 0, "a closed connection gives its bytes back");
        assert_eq!(
            b.try_push_data(Bytes::from_static(&[0; 4])),
            Err(PushError::Closed)
        );
        assert_eq!(gauge.bytes(), 0);
    }

    #[tokio::test]
    async fn oversized_frame_fits_into_empty_queue() {
        let (out, _rx) = channel(4);
        assert_eq!(out.try_push_data(Bytes::from_static(&[0; 9])), Ok(()));
    }

    #[tokio::test]
    async fn control_overtakes_queued_data() {
        let (out, mut rx) = channel(100);
        out.try_push_data(Bytes::from_static(b"data")).unwrap();
        out.push_control(Bytes::from_static(b"ctl")).unwrap();
        assert!(matches!(rx.next().await, Some(Outgoing::Control(_))));
        assert!(matches!(rx.next().await, Some(Outgoing::Data(_))));
    }

    #[tokio::test]
    async fn control_bytes_are_bounded_and_counted_until_taken_or_dropped() {
        const FRAME: usize = 64 * 1024;
        let gauge = Arc::new(BufferGauge::default());
        let (out, mut rx) = channel_in(8, gauge.clone());
        let frame = Bytes::from_static(&[0; FRAME]);
        for _ in 0..CONTROL_LIMIT / FRAME {
            out.push_control(frame.clone()).expect("fits");
        }
        assert_eq!(out.push_control(frame.clone()), Err(PushError::Closed));
        assert_eq!(gauge.bytes(), CONTROL_LIMIT);
        rx.next().await.expect("control frame");
        assert_eq!(gauge.bytes(), CONTROL_LIMIT - FRAME);
        out.push_control(frame).expect("fits again");
        drop(rx);
        assert_eq!(gauge.bytes(), 0);
    }

    #[tokio::test]
    async fn wait_for_room_wakes_on_drain_and_times_out() {
        let (out, mut rx) = channel(8);
        out.try_push_data(Bytes::from_static(&[0; 8])).unwrap();
        assert!(!out.wait_for_room(4, Duration::from_millis(20)).await);
        let waiter = tokio::spawn({
            let out = out.clone();
            async move { out.wait_for_room(4, Duration::from_secs(5)).await }
        });
        let Some(Outgoing::Data(b)) = rx.next().await else {
            panic!("expected data")
        };
        rx.written(b.len());
        assert!(waiter.await.unwrap());
    }

    /// The writer may still be stuck in a write when the room gives up on it.
    #[tokio::test]
    async fn a_closed_queue_takes_no_more_data() {
        let (out, _rx) = channel(8);
        out.try_push_data(Bytes::from_static(&[0; 8])).unwrap();
        out.close();
        assert_eq!(
            out.try_push_data(Bytes::from_static(&[0; 4])),
            Err(PushError::Closed)
        );
    }

    /// "Room" must mean that a push succeeds, or whoever waits would spin.
    #[tokio::test]
    async fn no_room_while_every_frame_slot_is_taken() {
        let (out, _rx) = channel(DATA_CAPACITY * 2);
        for _ in 0..DATA_CAPACITY {
            out.try_push_data(Bytes::from_static(&[0; 1])).unwrap();
        }
        assert_eq!(
            out.try_push_data(Bytes::from_static(&[0; 1])),
            Err(PushError::Full)
        );
        assert!(!out.wait_for_room(1, Duration::from_millis(20)).await);
    }
}
