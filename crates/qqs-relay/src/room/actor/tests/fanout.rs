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

/// A room started with a stuck subscriber and a chunk it waits on.
async fn waiting_room() -> (
    Client,
    Client,
    mpsc::Sender<RoomCmd>,
    Arc<super::super::Heartbeat>,
    tokio::task::JoinHandle<()>,
) {
    let mut actor = actor();
    let (host, mut member) = host_and_member(&mut actor).await;
    actor.on_frame(HOST, announce(vec![member.peer_id])).await;
    actor.on_frame(HOST, key_wrap(member.peer_id)).await;
    member.received();
    stall(&member);
    let beat = actor.heartbeat();
    let (commands, rx) = mpsc::channel(8);
    let room = tokio::spawn(actor.run(rx));
    let chunk = RoomCmd::Frame {
        from: HOST,
        conn: host.conn,
        frame: data_chunk(),
        held: None,
    };
    commands.send(chunk).await.expect("room open");
    (host, member, commands, beat, room)
}

/// Waiting on a subscriber holds the chunk back, not the actor: the
/// heartbeat shows it idle, and the stuck connection is still closed after
/// `stall_timeout`.
#[tokio::test(start_paused = true)]
async fn waiting_on_a_subscriber_leaves_the_actor_idle() {
    let (_host, member, commands, beat, room) = waiting_room().await;
    let stall_timeout = RoomConfig::for_tests().stall_timeout;
    tokio::time::sleep(stall_timeout / 2).await;
    assert_eq!(
        beat.busy_for(Instant::now()),
        None,
        "the actor is not stuck"
    );
    assert!(!member.out.is_closed());

    tokio::time::sleep(stall_timeout).await;
    assert!(member.out.is_closed(), "the stuck connection is closed");
    drop(commands);
    room.await.expect("room ends");
}

/// While a chunk waits on a slow subscriber, control frames are answered.
#[tokio::test(start_paused = true)]
async fn a_room_waiting_on_a_subscriber_answers_control() {
    let (_host, mut member, commands, _beat, room) = waiting_room().await;
    let ping = RoomCmd::Frame {
        from: member.peer_id,
        conn: member.conn,
        frame: Frame::control(0, &ControlMessage::Ping(Ping { ts: 7 })),
        held: None,
    };
    commands.send(ping).await.expect("room open");
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert_eq!(member.msg_types(), [MsgType::Pong]);
    drop(commands);
    room.await.expect("room ends");
}

/// The host can kick a stuck subscriber without waiting for `stall_timeout`.
#[tokio::test(start_paused = true)]
async fn kicking_a_stuck_subscriber_takes_effect_at_once() {
    let (host, member, commands, _beat, room) = waiting_room().await;
    let kick = ControlMessage::Kick(Kick {
        peer_id: member.peer_id,
        reason: None,
    });
    let kick = RoomCmd::Frame {
        from: HOST,
        conn: host.conn,
        frame: Frame::control(0, &kick),
        held: None,
    };
    commands.send(kick).await.expect("room open");
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert!(member.out.is_closed(), "kicked at once");
    drop(commands);
    room.await.expect("room ends");
}

/// Chunks behind the one that got a stuck subscriber dropped must not wait
/// for it again: its connection is closed but not gone yet, and waiting on a
/// closed queue returns at once, so the room would spin and starve the relay.
#[tokio::test(start_paused = true)]
async fn chunks_behind_a_dropped_subscriber_do_not_wait_for_it() {
    let mut actor = actor();
    let (_host, member) = host_and_member(&mut actor).await;
    let two_chunks = announce_file(FILE, 2048, vec![member.peer_id]);
    actor.on_frame(HOST, two_chunks).await;
    actor.on_frame(HOST, key_wrap(member.peer_id)).await;
    stall(&member);
    actor.on_frame(HOST, data_chunk()).await;
    assert!(member.out.is_closed(), "the stuck connection is closed");

    actor.receive(HOST, data_chunk(), None).await;
    assert!(
        actor.delivery_wait().is_none(),
        "nobody is left to wait for"
    );
}
