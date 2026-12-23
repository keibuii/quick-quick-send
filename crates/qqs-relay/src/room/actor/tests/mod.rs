//! Room actor behaviour, driven without sockets. Shared helpers live here;
//! the tests are split by topic.

mod control;
mod fanout;
mod files;
mod invites;
mod lifecycle;
mod membership;
mod presence;
mod quota;

use std::sync::Arc;
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use futures_util::FutureExt;
use qqs_protocol::{
    CloseRoom, ControlMessage, DEFAULT_CONTROL_FRAME_MAX, DataChunk, ErrorCode, FileAnnounce,
    FileDone, FileId, Frame, FrameLimits, KeyWrap, Kick, LeaveRoom, LockRoom, Message, MsgType,
    PeerApprove, PeerLeftReason, Ping, Role, RoomClosedReason, SendPolicy, WrapAlg, decode_frame,
};
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::{HOST, RoomActor};
use crate::outbound::{self, Outbound, OutboundRx, Outgoing};
use crate::quota::{IpPrefix, Quotas};
use crate::room::{
    ConnId, JoinError, JoinRequest, RoomCmd, RoomConfig, RoomInit, RoomSettings, Token,
};
use crate::stats::Stats;

const FILE: FileId = FileId([7; 16]);

impl RoomActor {
    /// A frame from a client, without the room a real session takes in the
    /// inbound budget for a chunk; returns once no chunk waits for a full
    /// subscriber, as the room's loop would get there.
    pub(super) async fn on_frame(&mut self, from: u32, frame: Frame) {
        self.receive(from, frame, None).await;
        self.go_on_sending();
        self.finish_waits().await;
    }

    async fn finish_waits(&mut self) {
        while let Some(wait) = self.delivery_wait() {
            wait.await;
            self.go_on_sending();
        }
    }

    /// Waits for and fans out every chunk held back by pacing.
    pub(super) async fn flush_paced(&mut self) {
        while let Some(due) = self.paced.next_due() {
            tokio::time::sleep_until(due).await;
            self.go_on_sending();
            self.finish_waits().await;
        }
    }
}

/// One peer's view of the room: what it was told and its queue.
struct Client {
    peer_id: u32,
    conn: ConnId,
    session_token: String,
    out: Outbound,
    rx: OutboundRx,
}

impl Client {
    /// Control frames queued so far, decoded.
    fn received(&mut self) -> Vec<Frame> {
        let limits = FrameLimits::new(1 << 20, DEFAULT_CONTROL_FRAME_MAX);
        let mut frames = Vec::new();
        while let Some(Some(Outgoing::Control(bytes))) = self.rx.next().now_or_never() {
            frames.push(decode_frame(&bytes, &limits).expect("relay frames decode"));
        }
        frames
    }

    /// Data frames queued so far; control frames queued with them are dropped.
    fn data_frames(&mut self) -> usize {
        let mut count = 0;
        while let Some(Some(item)) = self.rx.next().now_or_never() {
            if let Outgoing::Data(bytes) = item {
                self.rx.written(bytes.len());
                count += 1;
            }
        }
        count
    }

    /// Control messages queued so far, with the header `peer_id` (the source).
    fn messages(&mut self) -> Vec<(u32, ControlMessage)> {
        self.received()
            .into_iter()
            .filter_map(|f| match f.message() {
                Ok(Message::Control(msg)) => Some((f.peer_id, msg)),
                _ => None,
            })
            .collect()
    }

    fn msg_types(&mut self) -> Vec<MsgType> {
        self.received().into_iter().map(|f| f.msg_type).collect()
    }

    /// `(ok, code)` of the first `FILE_ANNOUNCE_ACK` queued so far.
    fn announce_ack(&mut self) -> Option<(bool, Option<ErrorCode>)> {
        self.messages().into_iter().find_map(|(_, m)| match m {
            ControlMessage::FileAnnounceAck(a) => Some((a.ok, a.code)),
            _ => None,
        })
    }

    fn error_code(&mut self) -> Option<ErrorCode> {
        self.messages().into_iter().find_map(|(_, m)| match m {
            ControlMessage::Error(e) => Some(e.code),
            _ => None,
        })
    }
}

/// Every client in these tests comes from the same network.
const CLIENT: IpPrefix = IpPrefix::V4(0xC000_0201);

fn actor_with(config: RoomConfig, init: RoomInit) -> RoomActor {
    actor_with_quotas(config, init, Quotas::unlimited())
}

fn actor_with_quotas(config: RoomConfig, init: RoomInit, quotas: Quotas) -> RoomActor {
    RoomActor::new(config, Arc::new(Stats::default()), quotas, init)
}

fn actor() -> RoomActor {
    actor_with(RoomConfig::for_tests(), RoomInit::open())
}

pub(super) fn request(role: Role) -> JoinRequest {
    JoinRequest {
        client: CLIENT,
        role,
        device_name: "device".into(),
        host_token: None,
        invite_id: None,
        session_token: None,
    }
}

fn try_join(actor: &mut RoomActor, request: JoinRequest) -> Result<Client, JoinError> {
    // Counted in the relay's buffer, as a session's queue is.
    let (out, rx) = outbound::channel_in(1 << 20, actor.quotas.transfers.gauge());
    let joined = actor.join(request, out.clone())?;
    Ok(Client {
        peer_id: joined.peer_id,
        conn: joined.conn,
        session_token: joined.session_token,
        out,
        rx,
    })
}

fn join(actor: &mut RoomActor, role: Role) -> Client {
    try_join(actor, request(role)).expect("join")
}

/// Host and one approved member, with their queues emptied.
async fn host_and_member(actor: &mut RoomActor) -> (Client, Client) {
    let mut host = join(actor, Role::Host);
    let mut member = join(actor, Role::Member);
    approve(actor, member.peer_id, true).await;
    host.received();
    member.received();
    (host, member)
}

pub(super) async fn approve(actor: &mut RoomActor, member: u32, approved: bool) {
    let msg = ControlMessage::PeerApprove(PeerApprove { approved });
    actor.on_frame(HOST, Frame::control(member, &msg)).await;
}

fn binary(msg_type: MsgType, to: u32) -> Frame {
    Frame::new(msg_type, to, Bytes::from_static(&[1; 32]))
}

fn key_wrap(to: u32) -> Frame {
    let mut buf = BytesMut::new();
    KeyWrap {
        file_id: FILE,
        wrap_alg: WrapAlg::PairKey,
        sealed: Bytes::from(vec![0; 60]),
    }
    .encode(&mut buf);
    Frame::new(MsgType::KeyWrap, to, buf.freeze())
}

fn announce(targets: Vec<u32>) -> Frame {
    announce_file(FILE, 10, targets)
}

fn announce_file(file_id: FileId, size: u64, targets: Vec<u32>) -> Frame {
    let chunk_size = 1024;
    let msg = ControlMessage::FileAnnounce(FileAnnounce {
        file_id,
        size,
        chunk_size,
        total_chunks: u32::try_from(size.div_ceil(u64::from(chunk_size))).expect("small test file"),
        targets,
    });
    Frame::control(0, &msg)
}

/// One chunk of the 10-byte test file: ciphertext plus tag.
fn data_chunk() -> Frame {
    let mut buf = BytesMut::new();
    DataChunk {
        file_id: FILE,
        chunk_index: 0,
        sealed: Bytes::from(vec![0; 10 + qqs_protocol::TAG_LEN]),
    }
    .encode(&mut buf);
    Frame::new(MsgType::DataChunk, 0, buf.freeze())
}

fn file_done(file_id: FileId) -> Frame {
    let mut buf = BytesMut::new();
    FileDone {
        file_id,
        sealed: Bytes::from(vec![0; 48]),
    }
    .encode(&mut buf);
    Frame::new(MsgType::FileDone, 0, buf.freeze())
}
