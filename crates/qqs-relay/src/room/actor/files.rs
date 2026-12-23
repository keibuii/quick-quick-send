//! The file table (owner, targets, subscribers) and the routing of file
//! messages by it (docs/design/03-wire-protocol.md, `peer_id` routing and
//! relay checks). New entries come from [`super::announce`].

use qqs_protocol::{
    Cancel, ControlMessage, DataChunk, ErrorCode, FileId, Frame, Message, MsgType, TAG_LEN,
};

use super::RoomActor;

/// Sent in `CANCEL` when a file's owner leaves the room for good.
const OWNER_LEFT: &str = "owner_left";

#[derive(Debug)]
pub(super) struct FileEntry {
    pub(super) owner: u32,
    pub(super) chunk_size: u32,
    pub(super) total_chunks: u32,
    /// Peers the owner announced the file to.
    pub(super) targets: Vec<u32>,
    /// Targets given the file key (`KEY_WRAP`); data fans out to them.
    pub(super) subscribers: Vec<u32>,
    /// Until `FILE_DONE` or the owner cancels; counts towards
    /// `max_concurrent_senders`.
    pub(super) sending: bool,
    /// Cancelled by its owner or stopped over a quota: no more `KEY_WRAP`
    /// or data, so nobody can be subscribed again.
    pub(super) halted: bool,
}

/// Where an owner's `DATA_CHUNK` goes.
#[derive(Debug)]
pub(super) struct ChunkRoute {
    pub(super) file_id: FileId,
    pub(super) receivers: Vec<u32>,
    /// File bytes in the chunk (ciphertext without its tag).
    pub(super) data_len: u64,
}

/// Why a file message is refused, sent back as `ERROR`.
pub(super) type Refusal = (ErrorCode, &'static str);

const UNKNOWN_FILE: Refusal = (ErrorCode::ProtocolViolation, "unknown file_id");
const NOT_OWNER: Refusal = (ErrorCode::ProtocolViolation, "not the file owner");
const NOT_A_TARGET: Refusal = (ErrorCode::PolicyViolation, "not a target of this file");
const HALTED: Refusal = (
    ErrorCode::ProtocolViolation,
    "file was cancelled or stopped",
);

impl RoomActor {
    fn owned_file(&mut self, from: u32, file_id: FileId) -> Result<&mut FileEntry, Refusal> {
        match self.files.get_mut(&file_id) {
            None => Err(UNKNOWN_FILE),
            Some(file) if file.owner != from => Err(NOT_OWNER),
            Some(file) => Ok(file),
        }
    }

    /// Only to a peer the owner announced one of its files to.
    pub(super) fn on_manifest(&self, from: u32, frame: &Frame) {
        let to = frame.peer_id;
        let invited = self
            .files
            .values()
            .any(|f| f.owner == from && f.targets.contains(&to));
        if invited {
            self.forward(from, frame);
        } else {
            self.refuse(from, NOT_A_TARGET);
        }
    }

    /// Forwards the owner's `KEY_WRAP` and subscribes its target to the file.
    pub(super) fn on_key_wrap(&mut self, from: u32, frame: &Frame) {
        let Ok(Message::KeyWrap(wrap)) = frame.message() else {
            return self.send_error(from, ErrorCode::ProtocolViolation, "bad KEY_WRAP");
        };
        match self.subscribe(from, wrap.file_id, frame.peer_id) {
            Ok(()) => self.forward(from, frame),
            Err(refusal) => self.refuse(from, refusal),
        }
    }

    fn subscribe(&mut self, from: u32, file_id: FileId, to: u32) -> Result<(), Refusal> {
        let file = self.owned_file(from, file_id)?;
        if file.halted {
            return Err(HALTED);
        }
        if !file.targets.contains(&to) {
            return Err(NOT_A_TARGET);
        }
        if !file.subscribers.contains(&to) {
            file.subscribers.push(to);
        }
        Ok(())
    }

    /// Who gets the owner's `DATA_CHUNK`: every subscriber for a broadcast,
    /// else the one subscriber it is addressed to. Nobody once the file is
    /// halted: chunks already on their way then are normal, not an error.
    pub(super) fn chunk_route(&self, from: u32, frame: &Frame) -> Result<ChunkRoute, Refusal> {
        let chunk = DataChunk::decode(&frame.payload)
            .map_err(|_| (ErrorCode::ProtocolViolation, "bad DATA_CHUNK"))?;
        let file = self.files.get(&chunk.file_id).ok_or(UNKNOWN_FILE)?;
        if file.owner != from {
            return Err(NOT_OWNER);
        }
        if chunk.chunk_index >= file.total_chunks {
            return Err((ErrorCode::ProtocolViolation, "chunk_index out of range"));
        }
        if chunk.sealed.len() > file.chunk_size as usize + TAG_LEN {
            return Err((ErrorCode::ProtocolViolation, "chunk larger than chunk_size"));
        }
        Ok(ChunkRoute {
            file_id: chunk.file_id,
            receivers: addressed(&file.subscribers, frame.peer_id),
            data_len: (chunk.sealed.len() - TAG_LEN) as u64,
        })
    }

    /// The file a `FILE_DONE` names, if it is `from`'s own.
    pub(super) fn check_file_done(
        &mut self,
        from: u32,
        frame: &Frame,
    ) -> Result<&mut FileEntry, Refusal> {
        let Ok(Message::FileDone(done)) = frame.message() else {
            return Err((ErrorCode::ProtocolViolation, "bad FILE_DONE"));
        };
        self.owned_file(from, done.file_id)
    }

    pub(super) fn on_file_done(&mut self, from: u32, frame: &Frame) {
        let receivers = match self.check_file_done(from, frame) {
            Ok(file) => {
                file.sending = false;
                addressed(&file.subscribers, frame.peer_id)
            }
            Err(refusal) => return self.refuse(from, refusal),
        };
        let out = frame.with_peer_id(from);
        for to in receivers {
            self.send_control(to, &out);
        }
    }

    /// `FILE_ACCEPT`, `FILE_REJECT`, `CHUNK_ACK`, `RESUME_REQUEST` and
    /// `FILE_VERIFIED` go to the file's owner, whatever `peer_id` says.
    pub(super) fn on_feedback(&mut self, from: u32, frame: &Frame) {
        let Some(file_id) = feedback_file_id(frame) else {
            return self.send_error(from, ErrorCode::ProtocolViolation, "bad file feedback");
        };
        let rejects = frame.msg_type == MsgType::FileReject;
        match self.owner_for_target(from, file_id, rejects) {
            Ok(owner) => self.send_control(owner, &frame.with_peer_id(from)),
            Err(refusal) => self.refuse(from, refusal),
        }
    }

    fn owner_for_target(&mut self, from: u32, id: FileId, leave: bool) -> Result<u32, Refusal> {
        let file = self.files.get_mut(&id).ok_or(UNKNOWN_FILE)?;
        if !file.targets.contains(&from) {
            return Err(NOT_A_TARGET);
        }
        if leave {
            file.subscribers.retain(|&s| s != from);
        }
        Ok(file.owner)
    }

    /// The owner cancels a file for every target; a target stops receiving
    /// it. Without `file_id`: every file `from` owns or is a target of.
    pub(super) fn on_cancel(&mut self, from: u32, frame: &Frame) {
        let Ok(Message::Control(ControlMessage::Cancel(cancel))) = frame.message() else {
            return self.send_error(from, ErrorCode::ProtocolViolation, "bad CANCEL");
        };
        let involved = |f: &FileEntry| f.owner == from || f.targets.contains(&from);
        let files: Vec<FileId> = match cancel.file_id {
            Some(id) if self.files.get(&id).is_some_and(involved) => vec![id],
            Some(_) => return self.refuse(from, UNKNOWN_FILE),
            None => self
                .files
                .iter()
                .filter(|(_, f)| involved(f))
                .map(|(id, _)| *id)
                .collect(),
        };
        for file_id in files {
            self.cancel_file(from, file_id, &cancel.reason);
        }
    }

    /// Sends one `CANCEL` per file, so receivers always learn which file.
    fn cancel_file(&mut self, from: u32, file_id: FileId, reason: &str) {
        let Some(file) = self.files.get_mut(&file_id) else {
            return;
        };
        let receivers = if file.owner == from {
            self.halt_file(file_id)
                .map(|(_, targets)| targets)
                .unwrap_or_default()
        } else {
            file.subscribers.retain(|&s| s != from);
            vec![file.owner]
        };
        let cancel = ControlMessage::Cancel(Cancel {
            file_id: Some(file_id),
            reason: reason.to_owned(),
        });
        let frame = Frame::control(from, &cancel);
        for to in receivers {
            self.send_control(to, &frame);
        }
    }

    /// Stops a file's data for good: it no longer counts as sending, nobody
    /// is subscribed and nobody can be again. Returns its owner and targets,
    /// or `None` if it was stopped before: they have been told already.
    pub(super) fn halt_file(&mut self, file_id: FileId) -> Option<(u32, Vec<u32>)> {
        let file = self.files.get_mut(&file_id).filter(|f| !f.halted)?;
        file.sending = false;
        file.halted = true;
        file.subscribers.clear();
        Some((file.owner, file.targets.clone()))
    }

    /// Forgets `peer` in the file table: files it owns are cancelled for
    /// their targets, and it stops receiving everyone else's.
    pub(super) fn drop_peer(&mut self, peer: u32) {
        let owned: Vec<FileId> = self
            .files
            .iter()
            .filter(|(_, f)| f.owner == peer)
            .map(|(id, _)| *id)
            .collect();
        for file_id in owned {
            self.cancel_file(peer, file_id, OWNER_LEFT);
            self.files.remove(&file_id);
        }
        for file in self.files.values_mut() {
            file.subscribers.retain(|&s| s != peer);
        }
    }

    pub(super) fn refuse(&self, to: u32, (code, reason): Refusal) {
        self.send_error(to, code, reason);
    }
}

/// `peer_id` 0 addresses every subscriber; otherwise only a subscriber.
fn addressed(subscribers: &[u32], to: u32) -> Vec<u32> {
    match to {
        0 => subscribers.to_vec(),
        to if subscribers.contains(&to) => vec![to],
        _ => Vec::new(),
    }
}

fn feedback_file_id(frame: &Frame) -> Option<FileId> {
    let Ok(Message::Control(msg)) = frame.message() else {
        return None;
    };
    match msg {
        ControlMessage::FileAccept(m) => Some(m.file_id),
        ControlMessage::FileReject(m) => Some(m.file_id),
        ControlMessage::ChunkAck(m) => Some(m.file_id),
        ControlMessage::ResumeRequest(m) => Some(m.file_id),
        ControlMessage::FileVerified(m) => Some(m.file_id),
        _ => None,
    }
}
