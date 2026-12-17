//! The room actor: joins and leaves, idle expiry, file table and routing of
//! control frames. Data fan-out lives in [`fanout`].

mod fanout;

use std::collections::HashMap;
use std::sync::Arc;

use qqs_protocol::{
    ControlMessage, ErrorCode, ErrorMsg, FileAnnounceAck, FileId, Frame, Message, MsgType,
    PeerJoined, PeerLeft, PeerLeftReason, Role,
};
use tokio::sync::mpsc;

use self::fanout::Peer;
use super::{JoinError, Joined, RoomCmd, RoomConfig, RoomInit, RoomSettings, Token};
use crate::outbound::Outbound;
use crate::stats::Stats;

#[derive(Debug)]
struct FileEntry {
    owner: u32,
    total_chunks: u32,
    subscribers: Vec<u32>,
}

#[derive(Debug)]
pub(super) struct RoomActor {
    code: String,
    config: RoomConfig,
    host_token: Option<Token>,
    settings: RoomSettings,
    idle_deadline: Option<tokio::time::Instant>,
    stats: Arc<Stats>,
    peers: HashMap<u32, Peer>,
    files: HashMap<FileId, FileEntry>,
    next_peer: u32,
}

impl RoomActor {
    pub(super) fn new(code: String, config: RoomConfig, stats: Arc<Stats>, init: RoomInit) -> Self {
        Self {
            code,
            config,
            host_token: init.host_token,
            settings: init.settings,
            idle_deadline: init.idle_deadline,
            stats,
            peers: HashMap::new(),
            files: HashMap::new(),
            next_peer: 1,
        }
    }

    pub(super) async fn run(mut self, mut rx: mpsc::Receiver<RoomCmd>) {
        while let Some(cmd) = self.next_cmd(&mut rx).await {
            match cmd {
                RoomCmd::Join {
                    role,
                    device_name,
                    host_token,
                    out,
                    reply,
                } => {
                    let joined = self.join(role, device_name, host_token.as_deref(), out);
                    let _ = reply.send(joined);
                }
                RoomCmd::Frame { from, frame } => self.on_frame(from, frame).await,
                RoomCmd::Leave { peer } => {
                    if self.leave(peer) {
                        break;
                    }
                }
            }
        }
        tracing::debug!(room = %self.code, "room closed");
    }

    /// The next command, or `None` once the room should close: every handle
    /// is gone or the idle deadline passed with no member joined.
    async fn next_cmd(&self, rx: &mut mpsc::Receiver<RoomCmd>) -> Option<RoomCmd> {
        let Some(deadline) = self.idle_deadline else {
            return rx.recv().await;
        };
        tokio::select! {
            cmd = rx.recv() => cmd,
            () = tokio::time::sleep_until(deadline) => {
                tracing::debug!(room = %self.code, "room idle, closing");
                None
            }
        }
    }

    fn join(
        &mut self,
        role: Role,
        device_name: String,
        host_token: Option<&str>,
        out: Outbound,
    ) -> Result<Joined, JoinError> {
        if role == Role::Host {
            self.check_host_token(host_token)?;
            if self.peers.values().any(|p| p.role == Role::Host) {
                return Err(JoinError::HostTaken);
            }
        } else {
            self.idle_deadline = None;
        }
        let peer_id = if role == Role::Host {
            1
        } else {
            self.next_peer.max(2)
        };
        self.next_peer = peer_id + 1;
        self.peers.insert(peer_id, Peer::new(role, out));
        if role == Role::Member {
            let msg = ControlMessage::PeerJoined(PeerJoined {
                peer_id,
                device_name,
                invite_id: None,
                reconnect: false,
            });
            self.send_control(1, &Frame::control(peer_id, &msg));
        }
        Ok(Joined {
            peer_id,
            send_policy: self.settings.send_policy,
        })
    }

    fn check_host_token(&self, presented: Option<&str>) -> Result<(), JoinError> {
        match &self.host_token {
            None => Ok(()),
            Some(token) if presented.is_some_and(|p| token.matches(p)) => Ok(()),
            Some(_) => Err(JoinError::BadHostToken),
        }
    }

    /// Returns `true` when the room is empty and the actor should stop.
    fn leave(&mut self, peer: u32) -> bool {
        self.peers.remove(&peer);
        self.files.retain(|_, f| f.owner != peer);
        for f in self.files.values_mut() {
            f.subscribers.retain(|&s| s != peer);
        }
        let msg = ControlMessage::PeerLeft(PeerLeft {
            peer_id: peer,
            reason: PeerLeftReason::Left,
            grace_seconds: 0,
        });
        let frame = Frame::control(0, &msg);
        let others: Vec<u32> = self.peers.keys().copied().collect();
        for p in others {
            self.send_control(p, &frame);
        }
        self.peers.is_empty()
    }

    async fn on_frame(&mut self, from: u32, frame: Frame) {
        match frame.msg_type {
            MsgType::DataChunk => self.on_data_chunk(from, frame).await,
            MsgType::FileAnnounce => self.on_announce(from, &frame),
            MsgType::KeyWrap => self.on_key_wrap(from, frame),
            MsgType::FileDone if frame.peer_id == 0 => {
                let Ok(Message::FileDone(done)) = frame.message() else {
                    return;
                };
                let subs = self.subscribers(done.file_id);
                let out = frame.with_peer_id(from);
                for s in subs {
                    self.send_control(s, &out);
                }
            }
            // Everything else is addressed: forward with the source as peer_id.
            _ if frame.peer_id != 0 => {
                let to = frame.peer_id;
                self.send_control(to, &frame.with_peer_id(from));
            }
            _ => {}
        }
    }

    fn on_announce(&mut self, from: u32, frame: &Frame) {
        let Ok(Message::Control(ControlMessage::FileAnnounce(a))) = frame.message() else {
            self.send_error(from, ErrorCode::ProtocolViolation, "bad FILE_ANNOUNCE");
            return;
        };
        self.files.insert(
            a.file_id,
            FileEntry {
                owner: from,
                total_chunks: a.total_chunks,
                subscribers: Vec::new(),
            },
        );
        let ack = ControlMessage::FileAnnounceAck(FileAnnounceAck {
            file_id: a.file_id,
            ok: true,
            code: None,
            message: None,
        });
        self.send_control(from, &Frame::control(0, &ack));
    }

    fn on_key_wrap(&mut self, from: u32, frame: Frame) {
        let Ok(Message::KeyWrap(k)) = frame.message() else {
            return;
        };
        let to = frame.peer_id;
        let Some(file) = self.files.get_mut(&k.file_id) else {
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

    fn subscribers(&self, file_id: FileId) -> Vec<u32> {
        self.files
            .get(&file_id)
            .map(|f| f.subscribers.clone())
            .unwrap_or_default()
    }

    fn send_control(&self, to: u32, frame: &Frame) {
        if let Some(p) = self.peers.get(&to) {
            let bytes = frame.to_bytes();
            let len = bytes.len();
            if p.out.push_control(bytes).is_ok() {
                self.stats.add_out(len);
            }
        }
    }

    fn send_error(&self, to: u32, code: ErrorCode, message: &str) {
        let msg = ControlMessage::Error(ErrorMsg {
            code,
            message: message.to_owned(),
            file_id: None,
            retry_after: None,
        });
        self.send_control(to, &Frame::control(0, &msg));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::outbound;

    fn bare_actor(init: RoomInit) -> RoomActor {
        let config = RoomConfig {
            lag_timeout: Duration::from_secs(1),
        };
        RoomActor::new("t".into(), config, Arc::new(Stats::default()), init)
    }

    fn sink() -> Outbound {
        outbound::channel(1024).0
    }

    #[tokio::test]
    async fn host_must_present_the_room_token() {
        let token = Token::generate().expect("random");
        let encoded = token.encode();
        let mut actor = bare_actor(RoomInit {
            host_token: Some(token),
            ..RoomInit::open()
        });
        let join = |actor: &mut RoomActor, presented: Option<&str>| {
            actor.join(Role::Host, "h".into(), presented, sink()).err()
        };
        assert_eq!(join(&mut actor, None), Some(JoinError::BadHostToken));
        assert_eq!(
            join(&mut actor, Some("wrong")),
            Some(JoinError::BadHostToken)
        );
        assert_eq!(join(&mut actor, Some(&encoded)), None);
        assert_eq!(join(&mut actor, Some(&encoded)), Some(JoinError::HostTaken));
    }

    #[tokio::test]
    async fn first_member_cancels_idle_expiry() {
        let mut actor = bare_actor(RoomInit {
            idle_deadline: Some(tokio::time::Instant::now()),
            ..RoomInit::open()
        });
        actor
            .join(Role::Host, "h".into(), None, sink())
            .expect("host joins");
        assert!(
            actor.idle_deadline.is_some(),
            "the host alone keeps the timer"
        );
        actor
            .join(Role::Member, "m".into(), None, sink())
            .expect("member joins");
        assert!(actor.idle_deadline.is_none());
    }
}
