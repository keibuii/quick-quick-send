//! Room actor behaviour, driven without sockets. Shared helpers live here;
//! the tests are split by topic.

mod files;
mod invites;
mod lifecycle;
mod membership;

use std::sync::Arc;
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use futures_util::FutureExt;
use qqs_protocol::{
    ControlMessage, DEFAULT_CONTROL_FRAME_MAX, ErrorCode, FileAnnounce, FileId, Frame, FrameLimits,
    KeyWrap, Kick, LockRoom, Message, MsgType, PeerApprove, PeerLeftReason, Ping, Role,
    RoomClosedReason, SendPolicy, WrapAlg, decode_frame,
};
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::{HOST, RoomActor};
use crate::outbound::{self, Outbound, OutboundRx, Outgoing};
use crate::room::{
    ConnId, JoinError, JoinRequest, RoomCmd, RoomConfig, RoomInit, RoomSettings, Token,
};
use crate::stats::Stats;

const FILE: FileId = FileId([7; 16]);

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

fn actor_with(config: RoomConfig, init: RoomInit) -> RoomActor {
    RoomActor::new("t".into(), config, Arc::new(Stats::default()), init)
}

fn actor() -> RoomActor {
    actor_with(RoomConfig::for_tests(), RoomInit::open())
}

pub(super) fn request(role: Role) -> JoinRequest {
    JoinRequest {
        role,
        device_name: "device".into(),
        host_token: None,
        invite_id: None,
        session_token: None,
    }
}

fn try_join(actor: &mut RoomActor, request: JoinRequest) -> Result<Client, JoinError> {
    let (out, rx) = outbound::channel(1 << 20);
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
