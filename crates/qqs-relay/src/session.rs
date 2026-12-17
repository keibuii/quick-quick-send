//! Transport-independent session: handshake, then frames → room actor.
//!
//! Transports decode frames into a bounded channel and drain an [`OutboundRx`]
//! onto the wire; everything between lives here.

use std::sync::Arc;
use std::time::Duration;

use qqs_protocol::{
    BudgetMode, ControlMessage, ErrorCode, ErrorMsg, Frame, Hello, Limits, Message,
    PROTOCOL_VERSION, RoomJoined, SendPolicy,
};
use tokio::sync::{mpsc, oneshot};

use crate::outbound::{self, OutboundRx};
use crate::room::{Registry, RoomCmd};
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

/// Creates the outbound queue for a new connection.
#[must_use]
pub fn outbound(cfg: &SessionConfig) -> (crate::outbound::Outbound, OutboundRx) {
    outbound::channel(cfg.per_receiver_queue)
}

/// Runs one connection to completion.
pub async fn run(
    cfg: SessionConfig,
    mut inbound: mpsc::Receiver<Frame>,
    out: crate::outbound::Outbound,
) {
    let reply = |frame: Frame| {
        let _ = out.push_control(frame.to_bytes());
    };

    // HELLO first, within 5 s.
    match tokio::time::timeout(HELLO_TIMEOUT, inbound.recv()).await {
        Ok(Some(f)) if matches!(f.message(), Ok(Message::Control(ControlMessage::Hello(_)))) => {}
        _ => return,
    }
    reply(Frame::control(
        0,
        &ControlMessage::Hello(Hello {
            protocol_version: PROTOCOL_VERSION,
            capabilities: vec!["wt".into(), "ws".into()],
            client: None,
            server: Some(concat!("qqs-relay/", env!("CARGO_PKG_VERSION")).into()),
        }),
    ));

    let Some(frame) = inbound.recv().await else {
        return;
    };
    let Ok(Message::Control(ControlMessage::JoinRoom(join))) = frame.message() else {
        reply(error(ErrorCode::ProtocolViolation, "expected JOIN_ROOM"));
        return;
    };
    let Some(room) = cfg.registry.get_or_create(&join.room_code, join.role) else {
        reply(error(ErrorCode::ProtocolViolation, "no such room"));
        return;
    };
    let (tx, rx) = oneshot::channel();
    let joined = room
        .send(RoomCmd::Join {
            role: join.role,
            device_name: join.device_name,
            out: out.clone(),
            reply: tx,
        })
        .await;
    let Some(peer_id) = (if joined {
        rx.await.ok().flatten()
    } else {
        None
    }) else {
        reply(error(ErrorCode::RoomFull, "cannot join"));
        return;
    };
    reply(Frame::control(
        0,
        &ControlMessage::RoomJoined(RoomJoined {
            peer_id,
            session_token: "bench".into(),
            limits: cfg.limits.clone(),
            send_policy: SendPolicy::HostAndMembers,
        }),
    ));

    while let Some(frame) = inbound.recv().await {
        cfg.stats
            .add_in(qqs_protocol::HEADER_LEN + frame.payload.len());
        if !room
            .send(RoomCmd::Frame {
                from: peer_id,
                frame,
            })
            .await
        {
            break;
        }
    }
    room.send(RoomCmd::Leave { peer: peer_id }).await;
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
