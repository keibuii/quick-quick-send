//! Limits seen from a client: the relay answers with the documented codes.

use std::time::Duration;

use qqs_loadtest::client::Conn;
use qqs_loadtest::host::Host;
use qqs_loadtest::payload::FilePlan;
use qqs_loadtest::peer::{Seat, join};
use qqs_protocol::{DEFAULT_CONTROL_FRAME_MAX, ErrorCode, FileId, FrameLimits};

use super::{CHUNK, Relay, Room, plan};

#[tokio::test]
async fn a_sixth_receiver_is_turned_away() {
    let relay = Relay::start(&[]).await;
    let room = Room::open(&relay, 5, plan(1024)).await;
    let code = room.members[0].seat.room_code.clone();
    let mut conn = relay.connect().await;
    let refused = join(&mut conn, &Seat::member(&code))
        .await
        .expect_err("room is full");
    assert!(refused.to_string().contains("ROOM_FULL"), "{refused}");
}

#[tokio::test]
async fn a_file_over_the_size_limit_is_refused_at_announce() {
    let overrides = [
        ("QQS_FILE__MAX_FILE_SIZE", "1MiB"),
        ("QQS_BUDGET__SAVER_MAX_FILE_SIZE", "512KiB"),
    ];
    let relay = Relay::start(&overrides).await;
    let room = Room::open(&relay, 1, plan(1024)).await;
    let ids = room.member_ids();
    let big_file = FilePlan::new(FileId([0x43; 16]), 2 * 1024 * 1024, CHUNK, true);
    let mut big = Host::new(room.host.conn, big_file);
    let refused = big.announce(&ids).await.expect("ack");
    assert_eq!(refused, Err(ErrorCode::FileTooLarge));
}

#[tokio::test]
async fn one_network_cannot_open_more_than_its_connections() {
    let relay = Relay::start(&[("QQS_PER_IP__MAX_CONNECTIONS", "2")]).await;
    let limits = FrameLimits::new(CHUNK, DEFAULT_CONTROL_FRAME_MAX);
    let first = relay.connect().await;
    let _second = relay.connect().await;
    let refused = Conn::connect(&relay.target(), limits).await;
    assert!(refused.is_err(), "a third connection is refused");
    assert_eq!(relay.metric("qqs_connections").await, 2);

    // Neither sends HELLO, so the relay ends both after its 5 s handshake
    // timeout, which frees their places.
    drop(first);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    while Conn::connect(&relay.target(), limits).await.is_err() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "an ended connection frees its place"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_room_waits_its_turn_when_the_relay_moves_data_for_one() {
    let relay = Relay::start(&[("QQS_CAPACITY__MAX_ACTIVE_TRANSFER_ROOMS", "1")]).await;
    let size = 256 * 1024;
    let mut first = Room::open(&relay, 1, plan(size)).await;
    let mut second = Room::seat(&relay, 1, plan(size)).await;
    let ids = second.member_ids();
    let refused = second.host.announce(&ids).await.expect("ack");
    assert_eq!(refused, Err(ErrorCode::ServerBusy));
    assert_eq!(relay.metric("qqs_transfer_rooms").await, 1);

    let first_ids = first.member_ids();
    let member = first.members.remove(0);
    let receiver = super::transfer::spawn_receiver(member, 0.0, size);
    first.host.send_file(0.0).await.expect("send");
    first
        .host
        .serve_until_verified(&first_ids)
        .await
        .expect("verify");
    receiver.await.expect("receiver");
    let accepted = second.host.announce(&ids).await.expect("ack");
    assert_eq!(accepted, Ok(()), "the slot is free once the file is done");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chunks_held_back_by_pacing_count_against_the_global_buffer() {
    const INBOUND: u64 = 256 * 1024;
    const QUEUE: u64 = 256 * 1024;
    let relay = Relay::start(&[
        ("QQS_BANDWIDTH__GLOBAL_EGRESS", "1Mbit/s"),
        ("QQS_BANDWIDTH__ROOM_EGRESS_MAX", "1Mbit/s"),
        ("QQS_CAPACITY__PER_ROOM_INBOUND", "256KiB"),
    ])
    .await;
    let size = 4 << 20;
    let mut room = Room::open(&relay, 1, plan(size)).await;
    let member = room.members.remove(0);
    let _receiver = super::transfer::spawn_receiver(member, 0.0, size);
    let mut host = room.host;
    tokio::spawn(async move { host.send_file(0.0).await });

    // The owner sends far faster than the room may send out, so chunks pile
    // up in front of the paced room; they must show in the gauge.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut buffered = 0;
    while buffered < INBOUND - u64::from(CHUNK) && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
        buffered = relay.metric("qqs_buffered_bytes").await;
    }
    assert!(
        buffered >= INBOUND - u64::from(CHUNK),
        "held-back chunks are not counted: {buffered} bytes"
    );
    for _ in 0..10 {
        let buffered = relay.metric("qqs_buffered_bytes").await;
        assert!(
            buffered <= INBOUND + QUEUE + u64::from(CHUNK),
            "the room holds more than its inbound budget: {buffered} bytes"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}
