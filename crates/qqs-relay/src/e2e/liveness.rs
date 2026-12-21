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
