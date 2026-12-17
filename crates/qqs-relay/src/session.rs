//! Transport-independent session: handshake, then frames → room actor.
//!
//! Transports decode frames into a bounded channel and drain an [`OutboundRx`]
//! onto the wire; everything between lives here.

use std::sync::Arc;
use std::time::Duration;

use qqs_protocol::{
    BudgetMode, ControlMessage, ErrorCode, ErrorMsg, Frame, Hello, JoinRoom, Limits, Message,
    PROTOCOL_VERSION, RoomJoined,
};
use tokio::sync::{mpsc, oneshot};

use crate::outbound::{self, Outbound, OutboundRx};
use crate::room::{JoinRequest, Joined, Registry, RoomCmd, RoomHandle};
use crate::stats::Stats;

/// Frames decoded by a transport, waiting for the session. Small so the
/// transport stops reading when the room actor pauses.
pub const INBOUND_CHANNEL: usize = 8;
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone)]
pub struct SessionConfig {
    pub registry: Registry,
    pub stats: Arc<Stats>,
    pub per_receiver_queue: usize,
    pub limits: Limits,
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
    outbound::channel(cfg.per_receiver_queue)
}

/// Runs one connection to completion: `HELLO`, `JOIN_ROOM`, then frames to the room.
pub async fn run(cfg: SessionConfig, mut inbound: mpsc::Receiver<Frame>, out: Outbound) {
    if !handshake(&mut inbound, &out).await {
        return;
    }
    let Some(frame) = inbound.recv().await else {
        return;
    };
    let Ok(Message::Control(ControlMessage::JoinRoom(join))) = frame.message() else {
        reply(
            &out,
            &error(ErrorCode::ProtocolViolation, "expected JOIN_ROOM"),
        );
        return;
    };
    let (room, joined) = match enter_room(&cfg, join, &out).await {
        Ok(entered) => entered,
        Err(refusal) => {
            reply(&out, &refusal);
            return;
        }
    };
    reply(&out, &room_joined(&cfg, &joined));
    forward(&cfg, &mut inbound, &out, &room, &joined).await;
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

/// Waits up to [`HELLO_TIMEOUT`] for the client's `HELLO` and answers it.
async fn handshake(inbound: &mut mpsc::Receiver<Frame>, out: &Outbound) -> bool {
    let hello = tokio::time::timeout(HELLO_TIMEOUT, inbound.recv()).await;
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

/// Joins the room named in `JOIN_ROOM`, or returns the `ERROR` to send back.
async fn enter_room(
    cfg: &SessionConfig,
    join: JoinRoom,
    out: &Outbound,
) -> Result<(RoomHandle, Joined), Frame> {
    let no_room = || error(ErrorCode::ProtocolViolation, "no such room");
    let room = cfg
        .registry
        .find(&join.room_code, join.role)
        .ok_or_else(no_room)?;
    let (tx, rx) = oneshot::channel();
    let cmd = RoomCmd::Join {
        request: JoinRequest {
            role: join.role,
            device_name: join.device_name,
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

fn room_joined(cfg: &SessionConfig, joined: &Joined) -> Frame {
    let msg = ControlMessage::RoomJoined(RoomJoined {
        peer_id: joined.peer_id,
        session_token: joined.session_token.clone(),
        limits: cfg.limits.clone(),
        send_policy: joined.send_policy,
    });
    Frame::control(0, &msg)
}

/// Hands every frame to the room until the client leaves, the room ends
/// this connection (kick, close, reconnect elsewhere) or the room is gone.
async fn forward(
    cfg: &SessionConfig,
    inbound: &mut mpsc::Receiver<Frame>,
    out: &Outbound,
    room: &RoomHandle,
    joined: &Joined,
) {
    loop {
        let frame = tokio::select! {
            frame = inbound.recv() => frame,
            () = out.closed() => None,
        };
        let Some(frame) = frame else {
            return;
        };
        cfg.stats
            .add_in(qqs_protocol::HEADER_LEN + frame.payload.len());
        let cmd = RoomCmd::Frame {
            from: joined.peer_id,
            conn: joined.conn,
            frame,
        };
        if !room.send(cmd).await {
            return;
        }
    }
}

fn error(code: ErrorCode, message: &str) -> Frame {
    Frame::control(
        0,
        &ControlMessage::Error(ErrorMsg {
            code,
            message: message.into(),
            file_id: None,
            retry_after: None,
        }),
    )
}

/// Limits announced in `ROOM_JOINED` for the bench relay.
#[must_use]
pub fn bench_limits(chunk_size: u32, max_receivers: u32) -> Limits {
    Limits {
        mode: BudgetMode::Normal,
        max_file_size: 2 * 1024 * 1024 * 1024,
        max_files_per_room: 200,
        max_room_upload: 5 * 1024 * 1024 * 1024,
        max_receivers,
        chunk_size,
    }
}
