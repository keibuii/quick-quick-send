//! The room's own counters and the quota checks on the data path
//! (docs/design/07-limits-and-quota.md, checks during a transfer): actual
//! upload against `retransmit_allowance`, egress against `max_room_egress`,
//! the owner's per-IP egress and the relay's egress budget. Control frames
//! have a limit of their own, `max_room_control_egress`: past it the room
//! closes, since without them nothing in it works any more.

use std::cell::Cell;
use std::time::Instant;

use qqs_protocol::{Cancel, ControlMessage, ErrorCode, ErrorMsg, FileId, Frame, RoomClosedReason};

use super::RoomActor;
use crate::quota::QuotaError;

/// `CANCEL` reason when the relay stops a file over a quota.
const QUOTA: &str = "quota";

/// What a member not approved yet may make the relay send, in bytes: many
/// times what pairing and its `PING`s take.
const PENDING_CONTROL_MAX: u64 = 64 * 1024;

/// Totals over the room's life: leaving does not give anything back.
#[derive(Debug, Default)]
pub(super) struct RoomUsage {
    pub(super) files: u32,
    pub(super) announced_bytes: u64,
    /// Announced bytes times each file's targets: what would be uploaded if
    /// every target needed its own copy.
    pub(super) targeted_bytes: u64,
    /// File bytes received in `DATA_CHUNK`s, resends included.
    uploaded_bytes: u64,
    egress_bytes: u64,
    /// Every control byte queued to the room's peers so far.
    control_sent: Cell<u64>,
    /// The part of it that approved peers caused.
    control_charged: u64,
}

impl RoomUsage {
    pub(super) fn control_sent(&self) -> u64 {
        self.control_sent.get()
    }

    pub(super) fn add_control(&self, bytes: u64) {
        self.control_sent.set(self.control_sent.get() + bytes);
    }
}

/// Why a file is stopped in the middle of a transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Overrun {
    code: ErrorCode,
    retry_after: Option<u32>,
}

impl Overrun {
    const ROOM: Self = Self {
        code: ErrorCode::RoomQuotaExceeded,
        retry_after: None,
    };
}

impl From<QuotaError> for Overrun {
    fn from(err: QuotaError) -> Self {
        Self {
            code: err.code(),
            retry_after: err.retry_after_secs(),
        }
    }
}

impl RoomActor {
    /// Counts `data_len` file bytes received. Each target may need a whole
    /// copy of its own (it accepted after the broadcast), plus resends up to
    /// `retransmit_allowance`.
    pub(super) fn charge_upload(&mut self, data_len: u64) -> Result<(), Overrun> {
        self.usage.uploaded_bytes += data_len;
        let allowance = 1.0 + self.config.retransmit_allowance;
        let allowed = self.usage.targeted_bytes as f64 * allowance;
        if self.usage.uploaded_bytes as f64 > allowed {
            return Err(Overrun::ROOM);
        }
        Ok(())
    }

    /// Counts `bytes` sent out for a file `owner` owns.
    pub(super) fn charge_egress(&mut self, owner: u32, bytes: u64) -> Result<(), Overrun> {
        self.usage.egress_bytes += bytes;
        self.quotas.budget.add_egress(bytes);
        if let Some(peer) = self.peers.get(&owner) {
            let charged = self
                .quotas
                .per_ip
                .add_egress(peer.client, bytes, Instant::now());
            charged.map_err(Overrun::from)?;
        }
        if self.usage.egress_bytes > self.config.max_room_egress {
            return Err(Overrun::ROOM);
        }
        Ok(())
    }

    /// Charges `from` for the control frames sent since `before`. The room pays
    /// only for approved peers: a stranger who knows its code must not be able
    /// to use up its limit, so such a member loses its own connection instead.
    pub(super) fn charge_control(&mut self, from: u32, before: u64) {
        let bytes = self.usage.control_sent() - before;
        let Some(peer) = self.peers.get_mut(&from).filter(|_| bytes > 0) else {
            return;
        };
        // Counted only: files are what a used-up network may not send.
        let _ = self
            .quotas
            .per_ip
            .add_egress(peer.client, bytes, Instant::now());
        if !peer.approved {
            peer.pending_control += bytes;
            if peer.pending_control > PENDING_CONTROL_MAX {
                peer.out.close();
            }
            return;
        }
        self.usage.control_charged += bytes;
        if self.usage.control_charged > self.config.max_room_control_egress {
            tracing::info!(room = self.log_id, "room closed over its control egress");
            self.closing.get_or_insert(RoomClosedReason::Quota);
        }
    }

    /// Stops a file that ran over a quota: `CANCEL` to its targets and an
    /// `ERROR` naming the file to its owner.
    pub(super) fn stop_file(&mut self, file_id: FileId, overrun: Overrun) {
        let Some((owner, targets)) = self.halt_file(file_id) else {
            return;
        };
        let cancel = ControlMessage::Cancel(Cancel {
            file_id: Some(file_id),
            reason: QUOTA.into(),
        });
        let cancel = Frame::control(0, &cancel);
        for to in targets {
            self.send_control(to, &cancel);
        }
        let error = ControlMessage::Error(ErrorMsg {
            code: overrun.code,
            message: "quota exceeded, file cancelled".into(),
            file_id: Some(file_id),
            retry_after: overrun.retry_after,
        });
        self.send_control(owner, &Frame::control(0, &error));
        tracing::info!(room = self.log_id, code = ?overrun.code, "file stopped over a quota");
    }
}
