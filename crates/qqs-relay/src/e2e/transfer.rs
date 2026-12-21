//! One owner, several receivers: everyone gets every byte, a slow receiver
//! does not hold the others back, and a dropped receiver catches up.

use std::time::{Duration, Instant};

use qqs_loadtest::client::Conn;
use qqs_loadtest::peer::join;
use qqs_loadtest::receiver::{Receiver, Until};
use tokio::task::JoinHandle;

use super::{Member, Relay, Room, plan};

const MIB: u64 = 1024 * 1024;

/// Runs a receiver to the end; returns it with its connection.
pub(super) fn spawn_receiver(member: Member, read_mbps: f64, size: u64) -> JoinHandle<Receiver> {
    tokio::spawn(async move {
        let Member { mut conn, .. } = member;
        let mut receiver = Receiver::new(plan(size), read_mbps);
        receiver
            .run(&mut conn, Until::Verified)
            .await
            .expect("receiver finishes");
        receiver
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn five_receivers_get_the_file_byte_for_byte() {
    let relay = Relay::start(&[]).await;
    let size = 4 * MIB + 123;
    let mut room = Room::open(&relay, 5, plan(size)).await;
    let ids = room.member_ids();
    let receivers: Vec<_> = room
        .members
        .drain(..)
        .map(|m| spawn_receiver(m, 0.0, size))
        .collect();

    room.host.send_file(0.0).await.expect("send");
    let outcome = room.host.serve_until_verified(&ids).await.expect("verify");
    assert_eq!(outcome.verified.len(), 5, "{outcome:?}");
    for receiver in receivers {
        assert_eq!(receiver.await.expect("task").verified, Some(true));
    }
    assert_eq!(room.host.resent_chunks, 0);
    // The owner uploaded each chunk once; the relay sent it to all five.
    let (bytes_in, bytes_out) = (
        relay.metric("qqs_bytes_in_total").await,
        relay.metric("qqs_bytes_out_total").await,
    );
    assert!(
        bytes_in >= size && bytes_in < size + size / 50,
        "{bytes_in}"
    );
    assert!(bytes_out >= 5 * size, "{bytes_out}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_slow_receiver_catches_up_without_slowing_the_others() {
    // A short lag budget and room for resends keep the test quick.
    let overrides = [
        ("QQS_CAPACITY__LAG_TIMEOUT", "200ms"),
        ("QQS_FILE__RETRANSMIT_ALLOWANCE", "2"),
    ];
    let relay = Relay::start(&overrides).await;
    // Well beyond what socket buffers absorb, or nobody looks slow.
    let size = 4 * MIB;
    let mut room = Room::open(&relay, 3, plan(size)).await;
    let ids = room.member_ids();
    let start = Instant::now();
    // 4 MiB at 16 Mbit/s takes ~2.1 s for the slow one.
    let receivers: Vec<_> = room
        .members
        .drain(..)
        .enumerate()
        .map(|(i, m)| spawn_receiver(m, if i == 0 { 16.0 } else { 0.0 }, size))
        .collect();

    room.host.send_file(0.0).await.expect("send");
    let outcome = room.host.serve_until_verified(&ids).await.expect("verify");
    assert_eq!(outcome.verified.len(), 3, "{outcome:?}");
    let mut finished = Vec::new();
    for receiver in receivers {
        let receiver = receiver.await.expect("task");
        assert_eq!(receiver.verified, Some(true));
        finished.push(receiver.completed.expect("complete") - start);
    }
    let (slow, fast) = (finished[0], &finished[1..]);
    assert!(slow >= Duration::from_secs(2), "slow one took {slow:?}");
    for &took in fast {
        assert!(took < Duration::from_secs(1), "a fast one took {took:?}");
    }
    assert!(
        room.host.resent_chunks > 0,
        "the slow one was never skipped"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_receiver_that_drops_mid_file_resumes_with_its_session() {
    let relay = Relay::start(&[]).await;
    let size = 2 * MIB;
    let mut room = Room::open(&relay, 2, plan(size)).await;
    let ids = room.member_ids();
    let steady = spawn_receiver(room.members.remove(1), 0.0, size);
    let Member {
        mut conn,
        seat,
        joined,
    } = room.members.remove(0);
    let dropping = tokio::spawn(async move {
        let mut receiver = Receiver::new(plan(size), 0.0);
        receiver
            .run(&mut conn, Until::Chunks(24))
            .await
            .expect("first part");
        drop(conn);
        receiver
    });

    // It misses the last quarter: within `retransmit_allowance` (0.5).
    room.host.send_file(40.0).await.expect("send");
    let mut receiver = dropping.await.expect("task");
    let mut conn: Conn = relay.connect().await;
    let again = join(&mut conn, &seat.rejoin(&joined))
        .await
        .expect("rejoin");
    assert_eq!(again.peer_id, joined.peer_id);
    receiver.request_missing(&mut conn).await.expect("resume");
    let resumed = tokio::spawn(async move {
        receiver
            .run(&mut conn, Until::Verified)
            .await
            .expect("resumed part");
        receiver
    });

    let outcome = room.host.serve_until_verified(&ids).await.expect("verify");
    assert_eq!(outcome.verified.len(), 2, "{outcome:?}");
    assert_eq!(steady.await.expect("task").verified, Some(true));
    assert_eq!(resumed.await.expect("task").verified, Some(true));
    assert!(room.host.resent_chunks > 0);
}
