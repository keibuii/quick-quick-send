//! `FILE_ANNOUNCE`: the send policy, the room's file limits and the cap on
//! concurrent senders, then a new entry in the file table
//! (docs/design/07-limits-and-quota.md). A well-formed announce is always
//! answered with `FILE_ANNOUNCE_ACK`, refusals included.

use std::collections::HashSet;
use std::time::Instant;

use qqs_protocol::{ControlMessage, ErrorCode, FileAnnounce, FileAnnounceAck, Frame, Message};

use super::RoomActor;
use super::files::FileEntry;
use super::usage::RoomUsage;
use crate::quota::Busy;
use crate::room::FileLimits;
use crate::room::policy::{self, Denied, Party};

impl RoomActor {
    pub(super) fn on_announce(&mut self, from: u32, frame: &Frame) {
        let Ok(Message::Control(ControlMessage::FileAnnounce(announce))) = frame.message() else {
            return self.send_error(from, ErrorCode::ProtocolViolation, "bad FILE_ANNOUNCE");
        };
        let mut targets = announce.targets.clone();
        targets.sort_unstable();
        targets.dedup();
        let verdict = self.admit(from, &announce, &targets);
        if verdict.is_ok() {
            self.record(from, &announce, targets);
        }
        let ack = ControlMessage::FileAnnounceAck(FileAnnounceAck {
            file_id: announce.file_id,
            ok: verdict.is_ok(),
            code: verdict.err().map(|d| d.code),
            message: verdict.err().map(|d| d.reason.to_owned()),
        });
        self.send_control(from, &Frame::control(0, &ack));
    }

    fn admit(&mut self, from: u32, announce: &FileAnnounce, targets: &[u32]) -> Result<(), Denied> {
        if self.files.contains_key(&announce.file_id) {
            return Err(refused(
                ErrorCode::ProtocolViolation,
                "file_id already announced",
            ));
        }
        let owner = self
            .party(from)
            .ok_or(refused(ErrorCode::ProtocolViolation, "no such peer"))?;
        let parties: Vec<(u32, Option<Party>)> =
            targets.iter().map(|&id| (id, self.party(id))).collect();
        policy::check_targets(self.settings.send_policy, from, owner, &parties)?;
        check_limits(&self.config.files, &self.usage, announce)?;
        self.check_senders(from)?;
        self.claim_transfer_slot()?;
        self.reserve_ip_quota(from, announce.size, targets.len())
    }

    /// A room starting to move data needs one of the relay's transfer slots.
    /// A slot taken here for a file then refused is given back after this
    /// command, with every other idle one.
    fn claim_transfer_slot(&mut self) -> Result<(), Denied> {
        if self.transfer_slot.is_none() {
            let slot = self.quotas.transfers.start().map_err(|busy| {
                let reason = match busy {
                    Busy::TooManyRooms => "too many rooms transferring",
                    Busy::BufferFull => "relay buffers are full",
                };
                refused(ErrorCode::ServerBusy, reason)
            })?;
            self.transfer_slot = Some(slot);
        }
        Ok(())
    }

    /// Gives the slot back once no file in the room is being sent and no
    /// chunk waits for pacing (`FILE_DONE` may overtake the last chunks).
    pub(super) fn release_idle_transfer_slot(&mut self) {
        let sending = self.files.values().any(|f| f.sending)
            || !self.paced.is_empty()
            || self.delivery.is_some();
        if self.transfer_slot.is_some() && !sending {
            self.transfer_slot = None;
        }
    }

    /// Last, since it counts the file against the owner's network.
    fn reserve_ip_quota(&self, from: u32, size: u64, targets: usize) -> Result<(), Denied> {
        let Some(peer) = self.peers.get(&from) else {
            return Ok(());
        };
        let egress = size.saturating_mul(targets as u64);
        let reserved = self
            .quotas
            .per_ip
            .reserve_file(peer.client, size, egress, Instant::now());
        reserved.map_err(|err| refused(err.code(), "per-IP daily quota reached"))
    }

    /// A new owner may start only while fewer than `max_concurrent_senders`
    /// owners are sending.
    fn check_senders(&self, from: u32) -> Result<(), Denied> {
        let sending: HashSet<u32> = self
            .files
            .values()
            .filter(|f| f.sending)
            .map(|f| f.owner)
            .collect();
        if sending.contains(&from) || sending.len() < self.config.max_concurrent_senders as usize {
            Ok(())
        } else {
            Err(refused(
                ErrorCode::ServerBusy,
                "too many senders in this room",
            ))
        }
    }

    fn record(&mut self, from: u32, announce: &FileAnnounce, targets: Vec<u32>) {
        self.usage.files += 1;
        self.usage.announced_bytes = self.usage.announced_bytes.saturating_add(announce.size);
        let targeted = announce.size.saturating_mul(targets.len() as u64);
        self.usage.targeted_bytes = self.usage.targeted_bytes.saturating_add(targeted);
        let entry = FileEntry {
            owner: from,
            chunk_size: announce.chunk_size,
            total_chunks: announce.total_chunks,
            targets,
            subscribers: Vec::new(),
            sending: true,
            halted: false,
        };
        self.files.insert(announce.file_id, entry);
    }
}

fn check_limits(
    limits: &FileLimits,
    usage: &RoomUsage,
    announce: &FileAnnounce,
) -> Result<(), Denied> {
    if !(limits.chunk_size_min..=limits.chunk_size_max).contains(&announce.chunk_size) {
        return Err(refused(
            ErrorCode::ProtocolViolation,
            "chunk_size out of range",
        ));
    }
    if announce.size > limits.max_file_size {
        return Err(refused(
            ErrorCode::FileTooLarge,
            "file larger than max_file_size",
        ));
    }
    if usage.files >= limits.max_files {
        return Err(refused(
            ErrorCode::TooManyFiles,
            "max_files_per_room reached",
        ));
    }
    if usage.announced_bytes.saturating_add(announce.size) > limits.max_room_upload {
        return Err(refused(
            ErrorCode::RoomQuotaExceeded,
            "max_room_upload reached",
        ));
    }
    Ok(())
}

const fn refused(code: ErrorCode, reason: &'static str) -> Denied {
    Denied { code, reason }
}
