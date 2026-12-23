//! Transport-independent session: handshake, then frames → room actor.
//!
//! Transports decode frames into a bounded channel and drain an [`OutboundRx`]
//! onto the wire; everything between lives here.

use std::sync::Arc;
use std::time::Duration;

use qqs_protocol::{
    ControlMessage, ErrorCode, ErrorMsg, Frame, Hello, JoinRoom, Message, MsgType, PROTOCOL_VERSION,
};
use tokio::sync::{mpsc, oneshot};

use crate::outbound::{self, Outbound, OutboundRx};
use crate::quota::{IpPrefix, QuotaError, Quotas};
use crate::room::{Held, JoinRequest, Joined, Registry, RoomCmd, RoomHandle, device_name};
use crate::stats::Stats;

/// Frames decoded by a transport, waiting for the session. Small because these
/// frames are not counted in `capacity.global_buffer`: a chunk is counted from
/// when the session gets it room in the room's inbound budget.
pub const INBOUND_CHANNEL: usize = 2;
/// For each handshake step: `HELLO`, then `JOIN_ROOM`.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone)]
pub struct SessionConfig {
    pub registry: Registry,
    pub stats: Arc<Stats>,
    pub quotas: Quotas,
    pub per_receiver_queue: usize,
    /// A joined connection that sends nothing this long is closed.
    pub idle_timeout: Duration,
}

/// How long a closing connection may take to write its last frames (such as
/// the `ERROR` that explains why it closes).
const FLUSH_TIMEOUT: Duration = Duration::from_secs(2);

/// Waits for a connection's writer to drain its queue after [`run`] returned,
/// then gives up. The writer ends by itself once every `Outbound` is dropped.
pub async fn flush(writer: tokio::task::JoinHandle<()>) {
    let abort = writer.abort_handle();
    if tokio::time::timeout(FLUSH_TIMEOUT, writer).await.is_err() {
        abort.abort();
    }
}

/// Creates the outbound queue for a new connection.
#[must_use]
pub fn outbound(cfg: &SessionConfig) -> (Outbound, OutboundRx) {
    outbound::channel_in(cfg.per_receiver_queue, cfg.quotas.transfers.gauge())
}

/// Runs one connection from `client` to completion: `HELLO`, `JOIN_ROOM`,
/// then frames to the room.
pub async fn run(
    cfg: SessionConfig,
    client: IpPrefix,
    mut inbound: mpsc::Receiver<Frame>,
    out: Outbound,
) {
    if !handshake(&mut inbound, &out).await {
        return;
    }
    let Ok(Some(frame)) = tokio::time::timeout(HANDSHAKE_TIMEOUT, inbound.recv()).await else {
        return;
    };
    let Ok(Message::Control(ControlMessage::JoinRoom(join))) = frame.message() else {
        reply(
            &out,
            &error(ErrorCode::ProtocolViolation, "expected JOIN_ROOM"),
        );
        return;
    };
    let (room, joined) = match enter_room(&cfg, client, join, &out).await {
        Ok(entered) => entered,
        Err(refusal) => {
            reply(&out, &refusal);
            return;
        }
    };
    forward(&cfg, &mut inbound, &out, &room, &joined).await;
    forward_last(&cfg, &mut inbound, &room, &joined).await;
    room.send(RoomCmd::Disconnected {
        peer: joined.peer_id,
        conn: joined.conn,
    })
    .await;
}

fn reply(out: &Outbound, frame: &Frame) {
    // A full control lane means the peer is stuck; the writer will close it.
    let _ = out.push_control(frame.to_bytes());
}

/// Waits up to [`HANDSHAKE_TIMEOUT`] for the client's `HELLO` and answers it.
async fn handshake(inbound: &mut mpsc::Receiver<Frame>, out: &Outbound) -> bool {
    let hello = tokio::time::timeout(HANDSHAKE_TIMEOUT, inbound.recv()).await;
    let Ok(Some(frame)) = hello else {
        return false;
    };
    if !matches!(
        frame.message(),
        Ok(Message::Control(ControlMessage::Hello(_)))
    ) {
        return false;
    }
    let answer = ControlMessage::Hello(Hello {
        protocol_version: PROTOCOL_VERSION,
        capabilities: vec!["wt".into(), "ws".into()],
        client: None,
        server: Some(concat!("qqs-relay/", env!("CARGO_PKG_VERSION")).into()),
    });
    reply(out, &Frame::control(0, &answer));
    true
}

/// Joins the room named in `JOIN_ROOM` (the room answers `ROOM_JOINED`), or
/// returns the `ERROR` to send back.
async fn enter_room(
    cfg: &SessionConfig,
    client: IpPrefix,
    join: JoinRoom,
    out: &Outbound,
) -> Result<(RoomHandle, Joined), Frame> {
    let now = std::time::Instant::now();
    let quota = &cfg.quotas.per_ip;
    quota.check_join_rate(client, now).map_err(quota_error)?;
    quota.check_lookups(now).map_err(quota_error)?;
    let no_room = || error(ErrorCode::ProtocolViolation, "no such room");
    let Some(room) = cfg.registry.find(&join.room_code, join.role) else {
        quota.lookup_failed(now);
        return Err(no_room());
    };
    let (tx, rx) = oneshot::channel();
    let cmd = RoomCmd::Join {
        request: JoinRequest {
            client,
            role: join.role,
            device_name: device_name::clean(&join.device_name),
            host_token: join.host_token,
            invite_id: join.invite_id,
            session_token: join.session_token,
        },
        out: out.clone(),
        reply: tx,
    };
    if !room.send(cmd).await {
        return Err(no_room());
    }
    match rx.await {
        Ok(Ok(joined)) => Ok((room, joined)),
        Ok(Err(e)) => Err(error(e.code(), &e.to_string())),
        // The room closed between lookup and join.
        Err(_) => Err(no_room()),
    }
}

/// Hands every frame to the room until the client leaves or goes silent for
/// `idle_timeout`, the room ends this connection (kick, close, reconnect
/// elsewhere) or the room is gone.
async fn forward(
    cfg: &SessionConfig,
    inbound: &mut mpsc::Receiver<Frame>,
    out: &Outbound,
    room: &RoomHandle,
    joined: &Joined,
) {
    loop {
        let frame = tokio::select! {
            frame = tokio::time::timeout(cfg.idle_timeout, inbound.recv()) => frame,
            () = out.closed() => Ok(None),
        };
        let Ok(Some(frame)) = frame else {
            // Closed before telling the room, so a room waiting on this
            // peer's queue sees it gone even while it handles nothing else.
            out.close();
            return;
        };
        cfg.stats
            .add_in(qqs_protocol::HEADER_LEN + frame.payload.len());
        let held = if frame.msg_type == MsgType::DataChunk {
            let Some(held) = hold(room, out, frame.payload.len()).await else {
                out.close();
                return;
            };
            Some(held)
        } else {
            None
        };
        let cmd = RoomCmd::Frame {
            from: joined.peer_id,
            conn: joined.conn,
            frame,
            held,
        };
        if !room.send(cmd).await {
            return;
        }
    }
}

/// Hands over the control frames that arrived before the connection closed: a
/// client that leaves for good closes it right behind `CLOSE_ROOM` or
/// `LEAVE_ROOM`. At most a full channel, so a client that keeps sending
/// cannot hold its closed connection open; chunks are resumed later instead.
async fn forward_last(
    cfg: &SessionConfig,
    inbound: &mut mpsc::Receiver<Frame>,
    room: &RoomHandle,
    joined: &Joined,
) {
    for _ in 0..INBOUND_CHANNEL {
        let Ok(frame) = inbound.try_recv() else {
            return;
        };
        cfg.stats
            .add_in(qqs_protocol::HEADER_LEN + frame.payload.len());
        if frame.msg_type == MsgType::DataChunk {
            continue;
        }
        let cmd = RoomCmd::Frame {
            from: joined.peer_id,
            conn: joined.conn,
            frame,
            held: None,
        };
        if !room.send(cmd).await {
            return;
        }
    }
}

/// Room for a chunk in the room's inbound budget; `None` if the connection
/// was closed meanwhile. Waiting stops reading this connection, which pushes
/// back on its sender.
async fn hold(room: &RoomHandle, out: &Outbound, len: usize) -> Option<Held> {
    tokio::select! {
        held = room.hold(len) => held,
        () = out.closed() => None,
    }
}

fn error(code: ErrorCode, message: &str) -> Frame {
    error_after(code, message, None)
}

fn quota_error(err: QuotaError) -> Frame {
    error_after(err.code(), &err.to_string(), err.retry_after_secs())
}

fn error_after(code: ErrorCode, message: &str, retry_after: Option<u32>) -> Frame {
    let msg = ControlMessage::Error(ErrorMsg {
        code,
        message: message.into(),
        file_id: None,
        retry_after,
    });
    Frame::control(0, &msg)
}
