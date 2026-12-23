//! Limits on control frames: what a room, a stranger and one file may make
//! the relay queue and send.

use super::*;
use qqs_protocol::Cancel;

const BIG: usize = 60_000;

fn small_room() -> RoomConfig {
    RoomConfig {
        max_room_control_egress: 10 * BIG as u64,
        ..RoomConfig::for_tests()
    }
}

fn big_manifest(to: u32) -> Frame {
    Frame::new(MsgType::Manifest, to, Bytes::from(vec![1; BIG]))
}

#[tokio::test]
async fn control_frames_count_in_the_budget_and_close_the_room_past_its_limit() {
    let mut actor = actor_with(small_room(), RoomInit::open());
    let (_host, mut member) = host_and_member(&mut actor).await;
    actor.on_frame(HOST, announce(vec![member.peer_id])).await;
    let before = actor.quotas.budget.used().0;
    for _ in 0..9 {
        actor.on_frame(HOST, big_manifest(member.peer_id)).await;
        member.received();
    }
    assert!(actor.quotas.budget.used().0 - before >= 9 * BIG as u64);
    assert_eq!(actor.closing, None);
    for _ in 0..2 {
        actor.on_frame(HOST, big_manifest(member.peer_id)).await;
    }
    assert_eq!(actor.closing, Some(RoomClosedReason::Quota));
}

/// Every refused frame is answered with a larger `ERROR`.
#[tokio::test]
async fn a_stranger_cannot_use_up_the_rooms_control_egress() {
    let mut actor = actor_with(small_room(), RoomInit::open());
    let _host = join(&mut actor, Role::Host);
    let mut stranger = join(&mut actor, Role::Member);
    let mut sent = 0;
    while !stranger.out.is_closed() {
        actor.on_frame(stranger.peer_id, key_wrap(HOST)).await;
        stranger.received();
        sent += 1;
        assert!(sent < 10_000, "the stranger is never cut off");
    }
    assert_eq!(actor.closing, None);
}

#[tokio::test]
async fn a_cancelled_file_is_cancelled_only_once() {
    let mut actor = actor();
    let (_host, mut member) = host_and_member(&mut actor).await;
    actor.on_frame(HOST, announce(vec![member.peer_id])).await;
    let cancel = ControlMessage::Cancel(Cancel {
        file_id: Some(FILE),
        reason: "user".into(),
    });
    for _ in 0..3 {
        actor.on_frame(HOST, Frame::control(0, &cancel)).await;
    }
    assert_eq!(member.msg_types(), [MsgType::Cancel]);
}

/// Host whose chunk waits for a member that reads nothing.
async fn held_back_room() -> (RoomActor, Client, Client) {
    let config = RoomConfig {
        retransmit_allowance: 10.0,
        ..RoomConfig::for_tests()
    };
    let mut actor = actor_with(config, RoomInit::open());
    let mut host = join(&mut actor, Role::Host);
    let (out, rx) = outbound::channel(1);
    let joined = actor
        .join(request(Role::Member), out.clone())
        .expect("join");
    let member = Client {
        peer_id: joined.peer_id,
        conn: joined.conn,
        session_token: joined.session_token,
        out,
        rx,
    };
    approve(&mut actor, member.peer_id, true).await;
    actor.on_frame(HOST, announce(vec![member.peer_id])).await;
    actor.on_frame(HOST, key_wrap(member.peer_id)).await;
    host.received();
    for _ in 0..2 {
        actor.receive(HOST, data_chunk(), None).await;
    }
    assert!(actor.delivery.is_some(), "a chunk waits");
    (actor, host, member)
}

#[tokio::test]
async fn repeated_file_done_frames_do_not_pile_up_behind_a_chunk() {
    let (mut actor, mut host, mut member) = held_back_room().await;
    for _ in 0..1000 {
        actor.receive(HOST, file_done(FILE), None).await;
    }
    assert_eq!(actor.paced.len(), 1);
    assert_eq!(host.error_code(), None);

    assert_eq!(member.data_frames(), 1, "the chunk it was too slow for");
    actor.go_on_sending();
    assert_eq!(member.data_frames(), 1);
    assert!(actor.paced.is_empty() && !actor.files[&FILE].sending);
}

#[tokio::test]
async fn a_bad_file_done_is_refused_at_once() {
    let (mut actor, mut host, _member) = held_back_room().await;
    let junk = Frame::new(MsgType::FileDone, 0, Bytes::from(vec![9; BIG]));
    actor.receive(HOST, junk, None).await;
    actor.receive(HOST, file_done(FileId([8; 16])), None).await;
    assert!(actor.paced.is_empty());
    assert_eq!(host.msg_types(), [MsgType::Error, MsgType::Error]);
}
