//! Limits seen from a client: the relay answers with the documented codes.

use qqs_loadtest::host::Host;
use qqs_loadtest::payload::FilePlan;
use qqs_loadtest::peer::{Seat, join};
use qqs_protocol::{ErrorCode, FileId};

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
