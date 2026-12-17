//! The file table: who owns each file and who is subscribed to it
//! (docs/design/02-room-model.md, rules).

use qqs_protocol::{Cancel, ControlMessage, ErrorCode, FileAnnounceAck, FileId, Frame, Message};

use super::RoomActor;

/// Sent in `CANCEL` when a file's owner leaves the room for good.
const OWNER_LEFT: &str = "owner_left";

#[derive(Debug)]
pub(super) struct FileEntry {
    pub(super) owner: u32,
    pub(super) total_chunks: u32,
    pub(super) subscribers: Vec<u32>,
}

impl RoomActor {
    pub(super) fn on_announce(&mut self, from: u32, frame: &Frame) {
        let Ok(Message::Control(ControlMessage::FileAnnounce(a))) = frame.message() else {
            return self.send_error(from, ErrorCode::ProtocolViolation, "bad FILE_ANNOUNCE");
        };
        let entry = FileEntry {
            owner: from,
            total_chunks: a.total_chunks,
            subscribers: Vec::new(),
        };
        self.files.insert(a.file_id, entry);
        let ack = ControlMessage::FileAnnounceAck(FileAnnounceAck {
            file_id: a.file_id,
            ok: true,
            code: None,
            message: None,
        });
        self.send_control(from, &Frame::control(0, &ack));
    }

    /// Forwards the owner's `KEY_WRAP` and subscribes its target to the file.
    pub(super) fn on_key_wrap(&mut self, from: u32, frame: Frame) {
        let Ok(Message::KeyWrap(wrap)) = frame.message() else {
            return;
        };
        let to = frame.peer_id;
        let Some(file) = self.files.get_mut(&wrap.file_id) else {
            return;
        };
        if file.owner != from || !self.peers.contains_key(&to) {
            return;
        }
        if !file.subscribers.contains(&to) {
            file.subscribers.push(to);
        }
        self.send_control(to, &frame.with_peer_id(from));
    }

    pub(super) fn on_file_done(&self, from: u32, frame: &Frame) {
        let Ok(Message::FileDone(done)) = frame.message() else {
            return;
        };
        let out = frame.with_peer_id(from);
        for to in self.subscribers(done.file_id) {
            self.send_control(to, &out);
        }
    }

    fn subscribers(&self, file_id: FileId) -> Vec<u32> {
        self.files
            .get(&file_id)
            .map(|f| f.subscribers.clone())
            .unwrap_or_default()
    }

    /// Forgets `peer` in the file table: files it owns are cancelled for
    /// their subscribers, and it stops receiving everyone else's.
    pub(super) fn drop_peer(&mut self, peer: u32) {
        let owned: Vec<FileId> = self
            .files
            .iter()
            .filter(|(_, f)| f.owner == peer)
            .map(|(id, _)| *id)
            .collect();
        for file_id in owned {
            let cancel = ControlMessage::Cancel(Cancel {
                file_id: Some(file_id),
                reason: OWNER_LEFT.into(),
            });
            let frame = Frame::control(peer, &cancel);
            for to in self.subscribers(file_id) {
                self.send_control(to, &frame);
            }
            self.files.remove(&file_id);
        }
        for file in self.files.values_mut() {
            file.subscribers.retain(|&s| s != peer);
        }
    }
}
