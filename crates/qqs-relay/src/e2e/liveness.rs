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
