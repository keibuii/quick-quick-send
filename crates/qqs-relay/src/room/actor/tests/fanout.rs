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

/// The healthcheck sees how long the actor has waited on that subscriber,
/// and that it is idle again once the room goes on.
#[tokio::test(start_paused = true)]
async fn waiting_on_a_subscriber_shows_in_the_heartbeat() {
    let mut actor = actor();
    let (host, member) = host_and_member(&mut actor).await;
    actor.on_frame(HOST, announce(vec![member.peer_id])).await;
    actor.on_frame(HOST, key_wrap(member.peer_id)).await;
    stall(&member);
    let beat = actor.heartbeat();
    let (commands, rx) = mpsc::channel(8);
    let room = tokio::spawn(actor.run(rx));
    assert_eq!(beat.busy_for(Instant::now()), None, "idle until a command");

    let stall_timeout = RoomConfig::for_tests().stall_timeout;
    let chunk = RoomCmd::Frame {
        from: HOST,
        conn: host.conn,
        frame: data_chunk(),
        held: None,
    };
    commands.send(chunk).await.expect("room open");
    tokio::time::sleep(stall_timeout / 2).await;
    let busy = beat.busy_for(Instant::now()).expect("on the chunk");
    assert!(busy >= stall_timeout / 2, "{busy:?}");

    tokio::time::sleep(stall_timeout).await;
    assert!(member.out.is_closed(), "the stuck connection is closed");
    assert_eq!(beat.busy_for(Instant::now()), None, "idle again");
    drop(commands);
    room.await.expect("room ends");
}
