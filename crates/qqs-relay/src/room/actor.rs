//! The room actor: owns all room state and handles one command at a time.
//! Membership lives in [`membership`], [`presence`] and [`invites`], the file table in
//! [`files`] and [`announce`], and data fan-out in [`fanout`]; every frame
//! passes [`policy::check`] first.

mod announce;
mod delivery;
mod fanout;
mod files;
mod invites;
mod membership;
mod paced;
mod peer;
mod presence;
#[cfg(test)]
mod tests;
mod usage;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use qqs_protocol::{
    BudgetMode, ControlMessage, ErrorCode, ErrorMsg, FileId, Frame, Message, MsgType,
    PeerLeftReason, RoomClosedReason,
};
use tokio::sync::mpsc;
use tokio::time::Instant;

use self::delivery::Delivery;
use self::files::FileEntry;
use self::paced::PacedQueue;
use self::peer::Peer;
use self::usage::RoomUsage;
use super::heartbeat::Heartbeat;
use super::policy::{self, Party};
use super::{ConnId, Held, RoomCmd, RoomConfig, RoomInit, RoomSettings, Token};
use crate::quota::{IpPrefix, OpenRoom, Quotas, RoomPacer, TransferSlot};
use crate::stats::Stats;

/// The host's `peer_id`; members get 2, 3, ... (docs/design/02-room-model.md).
const HOST: u32 = 1;

/// Rooms are named in logs by a number, never by their code: with so few
/// codes, even a hashed one would give the room away.
static NEXT_LOG_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug)]
pub(super) struct RoomActor {
    /// What logs call this room.
    log_id: u64,
    config: RoomConfig,
    host_token: Option<Token>,
    settings: RoomSettings,
    /// The room closes at this instant unless a member has joined.
    idle_deadline: Option<Instant>,
    lifetime_deadline: Instant,
    locked: bool,
    /// Networks whose pairing the host turned down since the last unlock.
    failed_networks: HashSet<IpPrefix>,
    /// Set when the room must close; the loop ends after the current command.
    closing: Option<RoomClosedReason>,
    stats: Arc<Stats>,
    quotas: Quotas,
    heartbeat: Arc<Heartbeat>,
    /// The budget mode the room was created in.
    mode: BudgetMode,
    /// Held while the room lives: counts it against its creator's network.
    _open_room: Option<OpenRoom>,
    /// This room's share of the relay's egress rate.
    pacer: RoomPacer,
    /// Chunks held back until the room's rate allows them, or behind `delivery`.
    paced: PacedQueue,
    /// The chunk some full subscribers have yet to take.
    delivery: Option<Delivery>,
    /// Held while a file is being sent, for `max_active_transfer_rooms`.
    transfer_slot: Option<TransferSlot>,
    peers: HashMap<u32, Peer>,
    /// Registered `invite_id`s not used yet.
    invites: HashSet<String>,
    files: HashMap<FileId, FileEntry>,
    usage: RoomUsage,
    next_peer: u32,
    next_conn: u64,
}

impl RoomActor {
    pub(super) fn new(
        config: RoomConfig,
        stats: Arc<Stats>,
        quotas: Quotas,
        init: RoomInit,
    ) -> Self {
        Self {
            log_id: NEXT_LOG_ID.fetch_add(1, Ordering::Relaxed),
            config,
            host_token: init.host_token,
            settings: init.settings,
            idle_deadline: init.idle_deadline,
            lifetime_deadline: Instant::now() + config.max_lifetime,
            locked: false,
            failed_networks: HashSet::new(),
            closing: None,
            stats,
            heartbeat: Arc::new(Heartbeat::new()),
            pacer: RoomPacer::new(quotas.egress.clone(), Instant::now().into_std()),
            paced: PacedQueue::default(),
            delivery: None,
            transfer_slot: None,
            quotas,
            mode: init.mode,
            _open_room: init.open_room,
            peers: HashMap::new(),
            invites: HashSet::new(),
            files: HashMap::new(),
            usage: RoomUsage::default(),
            next_peer: HOST + 1,
            next_conn: 0,
        }
    }

    /// Tells how long the actor has been on its current command.
    pub(super) fn heartbeat(&self) -> Arc<Heartbeat> {
        self.heartbeat.clone()
    }

    pub(super) async fn run(mut self, mut rx: mpsc::Receiver<RoomCmd>) {
        while self.closing.is_none() {
            let deadline = self.next_deadline();
            let delivery = self.delivery_wait();
            tokio::select! {
                cmd = rx.recv() => match cmd {
                    Some(cmd) => {
                        self.heartbeat.busy();
                        self.handle(cmd).await;
                    }
                    None => break,
                },
                () = tokio::time::sleep_until(deadline) => {
                    self.heartbeat.busy();
                    self.expire(Instant::now());
                }
                () = delivery::when_some(delivery) => self.heartbeat.busy(),
            }
            self.go_on_sending();
            self.release_idle_transfer_slot();
            self.heartbeat.idle();
        }
        if let Some(reason) = self.closing {
            self.close(reason);
        }
        tracing::debug!(room = self.log_id, reason = ?self.closing, "room closed");
    }

    async fn handle(&mut self, cmd: RoomCmd) {
        match cmd {
            RoomCmd::Join {
                request,
                out,
                reply,
            } => {
                let _ = reply.send(self.enter(request, out));
            }
            RoomCmd::Frame {
                from,
                conn,
                frame,
                held,
            } => {
                if self.is_current(from, conn) {
                    self.receive(from, frame, held).await;
                }
            }
            RoomCmd::CheckSeat {
                session_token,
                reply,
            } => {
                // Fails only if the asker has gone.
                let _ = reply.send(self.holds_seat(&session_token));
            }
            RoomCmd::Disconnected { peer, conn } => {
                if self.is_current(peer, conn) {
                    self.disconnect(peer);
                }
            }
        }
    }

    /// Whether `conn` is the live connection of `peer` (not one a reconnect replaced).
    fn is_current(&self, peer: u32, conn: ConnId) -> bool {
        self.peers
            .get(&peer)
            .is_some_and(|p| p.conn == conn && p.is_connected())
    }

    /// The earliest timer: a paced chunk due, idle room, room lifetime, or a
    /// peer's grace period or approval deadline.
    fn next_deadline(&self) -> Instant {
        self.peers
            .values()
            .flat_map(|p| [p.grace_deadline, p.approval_deadline])
            .flatten()
            .chain(self.paced.next_due().filter(|_| self.delivery.is_none()))
            .chain(self.idle_deadline)
            .chain(self.pacer.idle_deadline().map(Instant::from_std))
            .fold(self.lifetime_deadline, Instant::min)
    }

    /// A frame from `from`; `held` is a `DATA_CHUNK`'s room in the inbound budget.
    async fn receive(&mut self, from: u32, frame: Frame, held: Option<Held>) {
        let before = self.usage.control_sent();
        self.check_and_dispatch(from, frame, held).await;
        self.charge_control(from, before);
    }

    async fn check_and_dispatch(&mut self, from: u32, frame: Frame, held: Option<Held>) {
        let Some(sender) = self.party(from) else {
            return;
        };
        let to = match frame.peer_id {
            0 => None,
            id => match self.party(id) {
                Some(party) => Some(party),
                None => return self.send_error(from, ErrorCode::ProtocolViolation, "no such peer"),
            },
        };
        let send_policy = self.settings.send_policy;
        if let Err(denied) = policy::check(send_policy, sender, frame.msg_type, to) {
            return self.send_error(from, denied.code, denied.reason);
        }
        self.dispatch(from, frame, held).await;
    }

    async fn dispatch(&mut self, from: u32, frame: Frame, held: Option<Held>) {
        match frame.msg_type {
            MsgType::Ping => self.on_ping(from, &frame),
            MsgType::PeerApprove => self.on_approve(&frame),
            MsgType::Kick => self.on_kick(&frame),
            MsgType::LockRoom => self.on_lock(&frame),
            MsgType::InviteUpdate => self.on_invite_update(&frame),
            MsgType::CloseRoom => self.closing = Some(RoomClosedReason::ClosedByHost),
            MsgType::LeaveRoom => self.remove_member(from, Some(PeerLeftReason::Left)),
            MsgType::FileAnnounce => self.on_announce(from, &frame),
            MsgType::Manifest => self.on_manifest(from, &frame),
            MsgType::KeyWrap => self.on_key_wrap(from, &frame),
            MsgType::DataChunk => self.on_data_chunk(from, frame, held),
            MsgType::FileDone => self.on_file_done_in_order(from, frame),
            MsgType::FileAccept
            | MsgType::FileReject
            | MsgType::ChunkAck
            | MsgType::ResumeRequest
            | MsgType::FileVerified => self.on_feedback(from, &frame),
            MsgType::Cancel => self.on_cancel(from, &frame),
            MsgType::PakeMsg | MsgType::KeyConfirm if frame.peer_id != 0 => {
                if self.pairing_frame_allowed(from, &frame) {
                    self.forward(from, &frame);
                }
            }
            MsgType::Error if frame.peer_id != 0 => self.forward(from, &frame),
            _ => {}
        }
    }

    fn party(&self, peer: u32) -> Option<Party> {
        self.peers.get(&peer).map(Peer::party)
    }

    fn on_ping(&self, from: u32, frame: &Frame) {
        if let Ok(Message::Control(ControlMessage::Ping(ping))) = frame.message() {
            self.send_control(from, &Frame::control(0, &ControlMessage::Pong(ping)));
        }
    }

    /// Relays an addressed frame, rewriting its `peer_id` to the source.
    fn forward(&self, from: u32, frame: &Frame) {
        self.send_control(frame.peer_id, &frame.with_peer_id(from));
    }

    fn send_control(&self, to: u32, frame: &Frame) {
        let Some(peer) = self.peers.get(&to) else {
            return;
        };
        let bytes = frame.to_bytes();
        let len = bytes.len();
        if peer.out.push_control(bytes).is_ok() {
            self.stats.add_out(len);
            self.usage.add_control(len as u64);
            self.quotas.budget.add_egress(len as u64);
        } else {
            // A full control lane means the peer reads nothing: dropping
            // the frame would leave it out of step with the room for good.
            peer.out.close();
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
