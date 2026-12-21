//! Fan-out when a subscriber stops taking data.

use super::*;

/// Every byte of the member's queue taken by data its writer never sends.
fn stall(member: &Client) {
    let limit = member.out.limit();
    member
        .out
        .try_push_data(Bytes::from(vec![0; limit]))
        .expect("an empty queue takes one frame");
}

/// With nobody else to send to, the relay holds the owner back for a
/// subscriber that is merely slow, but not forever for one that takes
/// nothing: past `stall_timeout` its connection is closed and the room
/// goes on.
#[tokio::test(start_paused = true)]
async fn a_subscriber_that_takes_nothing_is_dropped() {
    let mut actor = actor();
    let (_host, member) = host_and_member(&mut actor).await;
    actor.on_frame(HOST, announce(vec![member.peer_id])).await;
    actor.on_frame(HOST, key_wrap(member.peer_id)).await;
    stall(&member);

    let start = Instant::now();
    let sent = tokio::time::timeout(
        RoomConfig::for_tests().stall_timeout * 10,
        actor.on_frame(HOST, data_chunk()),
    )
    .await;
    assert!(sent.is_ok(), "the actor must not wait forever");
    assert!(member.out.is_closed(), "the stuck connection is closed");
    assert!(start.elapsed() >= RoomConfig::for_tests().stall_timeout);
}
