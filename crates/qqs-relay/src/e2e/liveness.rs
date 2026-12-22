//! Dead peers: the relay closes a connection it hears nothing from, and
//! keeps one that pings.

use std::time::Duration;

use qqs_protocol::{ControlMessage, Frame, MsgType, Ping};

use super::{Relay, Room, plan};

const IDLE: (&str, &str) = ("QQS_TRANSPORT__IDLE_TIMEOUT", "1s");

#[tokio::test]
async fn a_silent_connection_is_closed_and_a_pinging_one_kept() {
    let relay = Relay::start(&[IDLE]).await;
    let Room {
        mut host,
        mut members,
    } = Room::open(&relay, 1, plan(1024)).await;
    let member = &mut members[0];

    let pinging = async {
        for ts in 0..8 {
            let ping = ControlMessage::Ping(Ping { ts });
            member
                .conn
                .send(&Frame::control(0, &ping))
                .await
                .expect("ping");
            member.conn.expect(MsgType::Pong).await.expect("pong");
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    };
    let silent_closed = async {
        let closed = async { while host.conn.recv().await.is_some() {} };
        tokio::time::timeout(Duration::from_secs(5), closed).await
    };
    let ((), closed) = tokio::join!(pinging, silent_closed);
    assert!(closed.is_ok(), "the silent host is disconnected");
}

/// A sender that dies while its chunks wait for a paced room is let go at
/// once, not once the room has worked through what it sent before.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sender_that_dies_mid_transfer_is_let_go_at_once() {
    let relay = Relay::start(&[
        ("QQS_BANDWIDTH__GLOBAL_EGRESS", "1Mbit/s"),
        ("QQS_BANDWIDTH__ROOM_EGRESS_MAX", "1Mbit/s"),
        ("QQS_CAPACITY__PER_ROOM_INBOUND", "512KiB"),
    ])
    .await;
    let size = 8 << 20;
    let mut room = Room::open(&relay, 1, plan(size)).await;
    let member = room.members.remove(0);
    let _receiver = super::transfer::spawn_receiver(member, 0.0, size);
    let mut host = room.host;
    let sending = tokio::spawn(async move { host.send_file(0.0).await });

    // Wait until the owner is held back by the paced room.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while relay.metric("qqs_buffered_bytes").await < 512 * 1024 - u64::from(super::CHUNK) {
        assert!(tokio::time::Instant::now() < deadline, "never held back");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    sending.abort();
    let _ = sending.await;

    let died = tokio::time::Instant::now();
    while relay.metric("qqs_connections").await > 1 {
        assert!(
            died.elapsed() < Duration::from_secs(2),
            "the dead sender's connection is still open"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The relay pings every WebSocket, so that writing to a peer that is gone
/// fails and its connection is closed even when nothing else is sent to it.
#[tokio::test]
async fn the_relay_pings_websocket_clients() {
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::Message;
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;

    let relay = Relay::start(&[IDLE]).await;
    let mut request = format!("ws://{}/v1/ws", relay.target().addr)
        .into_client_request()
        .expect("request");
    let headers = request.headers_mut();
    headers.insert("Sec-WebSocket-Protocol", "qqs.v1".parse().expect("header"));
    headers.insert("Origin", super::ORIGIN.parse().expect("header"));
    let (mut ws, _) = tokio_tungstenite::connect_async(request)
        .await
        .expect("connect");
    let first = tokio::time::timeout(Duration::from_secs(1), ws.next()).await;
    assert!(
        matches!(first, Ok(Some(Ok(Message::Ping(_))))),
        "no ping before idle_timeout: {first:?}"
    );
}

/// A phone that stops reading mid-file (screen off, app killed) is let go
/// after `stall_timeout`, with more chunks still waiting behind the one it did
/// not take. One worker thread, as in production: a room that spins on the
/// dead connection would take the whole relay with it.
#[tokio::test]
async fn a_receiver_that_stops_reading_does_not_hang_the_relay() {
    let relay = Relay::start(&[
        ("QQS_CAPACITY__LAG_TIMEOUT", "200ms"),
        ("QQS_CAPACITY__STALL_TIMEOUT", "1s"),
    ])
    .await;
    let mut room = Room::open(&relay, 1, plan(16 << 20)).await;
    let _stuck = room.members.remove(0);
    let mut host = room.host;
    let _sending = tokio::spawn(async move { host.send_file(0.0).await });

    let start = tokio::time::Instant::now();
    while relay.metric("qqs_connections").await > 1 {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the stuck connection is still open"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(start.elapsed() >= Duration::from_secs(1), "never held back");
}
