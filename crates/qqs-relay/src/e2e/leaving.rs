//! Leaving for good. Browsers close the connection right behind the last
//! message, so both reach the session at the same time.

use std::net::{IpAddr, Ipv4Addr};

use qqs_protocol::{
    BudgetMode, CloseRoom, ControlMessage, DEFAULT_CONTROL_FRAME_MAX, Frame, FrameLimits, Hello,
    JoinRoom, LeaveRoom, Message, PROTOCOL_VERSION, PeerLeftReason, Role, SendPolicy, decode_frame,
};
use tokio::sync::mpsc;

use super::{CHUNK, EXAMPLE};
use crate::config::Config;
use crate::outbound::{OutboundRx, Outgoing};
use crate::quota::IpPrefix;
use crate::room::RoomSettings;
use crate::server;
use crate::session::{self, SessionConfig};

const CLIENT: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
/// A message lost now and then cannot go unnoticed.
const TRIES: usize = 20;

fn relay() -> SessionConfig {
    let overrides = [
        ("QQS_PER_IP__MAX_OPEN_ROOMS", "100"),
        ("QQS_PER_IP__JOIN_RATE", "1000/min"),
    ];
    let env = overrides.map(|(k, v)| (k.to_owned(), v.to_owned()));
    let config = Config::from_toml(EXAMPLE, env).expect("config");
    server::build(&config).expect("app").http.ws.session
}

fn create_room(cfg: &SessionConfig) -> (String, String) {
    let settings = RoomSettings {
        send_policy: SendPolicy::HostAndMembers,
        shared_code: true,
    };
    let now = std::time::Instant::now();
    let open_room = cfg.quotas.per_ip.open_room(IpPrefix::from(CLIENT), now);
    let room = cfg
        .registry
        .create(settings, BudgetMode::Normal, open_room.expect("quota"))
        .expect("room");
    (room.code, room.host_token.encode())
}

fn join(room_code: &str, host_token: Option<String>) -> ControlMessage {
    ControlMessage::JoinRoom(JoinRoom {
        room_code: room_code.into(),
        role: host_token.as_ref().map_or(Role::Member, |_| Role::Host),
        device_name: "test".into(),
        host_token,
        invite_id: None,
        session_token: None,
    })
}

/// A connection that has sent `join`, and maybe `last` with its close behind it.
async fn connect(
    cfg: &SessionConfig,
    join: ControlMessage,
    last: Option<ControlMessage>,
) -> (mpsc::Sender<Frame>, OutboundRx, tokio::task::JoinHandle<()>) {
    let (tx, rx) = mpsc::channel(8);
    let (out, out_rx) = session::outbound(cfg);
    let hello = ControlMessage::Hello(Hello {
        protocol_version: PROTOCOL_VERSION,
        capabilities: vec!["ws".into()],
        client: None,
        server: None,
    });
    let closing = last.is_some();
    for message in [Some(hello), Some(join), last].into_iter().flatten() {
        tx.send(Frame::control(0, &message)).await.expect("queued");
    }
    if closing {
        out.close();
    }
    let running = tokio::spawn(session::run(cfg.clone(), IpPrefix::from(CLIENT), rx, out));
    (tx, out_rx, running)
}

#[tokio::test]
async fn closing_the_room_counts_although_the_host_disconnects_at_once() {
    let cfg = relay();
    for _ in 0..TRIES {
        let (code, token) = create_room(&cfg);
        let close = ControlMessage::CloseRoom(CloseRoom {});
        let (_tx, _rx, running) = connect(&cfg, join(&code, Some(token)), Some(close)).await;
        running.await.expect("session ends");
    }
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert_eq!(cfg.registry.len(), 0, "rooms left open");
}

#[tokio::test]
async fn leaving_counts_although_the_member_disconnects_at_once() {
    let cfg = relay();
    for _ in 0..TRIES {
        let (code, token) = create_room(&cfg);
        let (_tx, mut host, _) = connect(&cfg, join(&code, Some(token)), None).await;
        let leave = ControlMessage::LeaveRoom(LeaveRoom {});
        while !matches!(next(&mut host).await, ControlMessage::RoomJoined(_)) {}
        let (_tx, _rx, running) = connect(&cfg, join(&code, None), Some(leave)).await;
        running.await.expect("session ends");
        let left = loop {
            if let ControlMessage::PeerLeft(left) = next(&mut host).await {
                break left;
            }
        };
        assert_eq!(left.reason, PeerLeftReason::Left);
    }
}

async fn next(rx: &mut OutboundRx) -> ControlMessage {
    let Some(Outgoing::Control(bytes)) = rx.next().await else {
        panic!("no control frame");
    };
    let frame = decode_frame(&bytes, &FrameLimits::new(CHUNK, DEFAULT_CONTROL_FRAME_MAX));
    match frame.expect("frame").message() {
        Ok(Message::Control(message)) => message,
        other => panic!("not a control message: {other:?}"),
    }
}
