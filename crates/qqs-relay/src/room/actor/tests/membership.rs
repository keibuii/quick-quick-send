//! Joining, approval, kick, lock and routing between host and members.

use super::*;

#[tokio::test]
async fn host_must_present_the_room_token() {
    let token = Token::generate().expect("random");
    let encoded = token.encode();
    let mut actor = actor_with(
        RoomConfig::for_tests(),
        RoomInit {
            host_token: Some(token),
            ..RoomInit::open()
        },
    );
    let host = |token: Option<&str>| JoinRequest {
        host_token: token.map(str::to_owned),
        ..request(Role::Host)
    };
    assert_eq!(
        try_join(&mut actor, host(None)).err(),
        Some(JoinError::BadHostToken)
    );
    assert_eq!(
        try_join(&mut actor, host(Some("x"))).err(),
        Some(JoinError::BadHostToken)
    );
    assert!(try_join(&mut actor, host(Some(&encoded))).is_ok());
    assert_eq!(
        try_join(&mut actor, host(Some(&encoded))).err(),
        Some(JoinError::HostTaken)
    );
}

#[tokio::test]
async fn first_approved_member_cancels_idle_expiry() {
    let mut actor = actor_with(
        RoomConfig::for_tests(),
        RoomInit {
            idle_deadline: Some(Instant::now()),
            ..RoomInit::open()
        },
    );
    join(&mut actor, Role::Host);
    assert!(
        actor.idle_deadline.is_some(),
        "the host alone keeps the timer"
    );
    let member = join(&mut actor, Role::Member);
    assert!(
        actor.idle_deadline.is_some(),
        "a member waiting for approval does not"
    );
    approve(&mut actor, member.peer_id, true).await;
    assert!(actor.idle_deadline.is_none());
}

#[tokio::test]
async fn pending_member_may_only_pair_with_the_host() {
    let mut actor = actor();
    let mut host = join(&mut actor, Role::Host);
    let mut member = join(&mut actor, Role::Member);
    assert_eq!(host.msg_types(), [MsgType::PeerJoined]);

    actor
        .on_frame(member.peer_id, binary(MsgType::PakeMsg, HOST))
        .await;
    assert_eq!(host.received()[0].peer_id, member.peer_id);

    actor.on_frame(HOST, key_wrap(member.peer_id)).await;
    assert_eq!(host.error_code(), Some(ErrorCode::PolicyViolation));
    assert!(
        member.msg_types().is_empty(),
        "no key reaches a pending member"
    );

    actor.on_frame(member.peer_id, announce(vec![HOST])).await;
    assert_eq!(member.error_code(), Some(ErrorCode::PolicyViolation));
}

#[tokio::test]
async fn approval_is_forwarded_and_opens_the_file_path() {
    let mut actor = actor();
    let mut host = join(&mut actor, Role::Host);
    let mut member = join(&mut actor, Role::Member);
    approve(&mut actor, member.peer_id, true).await;
    let told = member.messages();
    assert!(matches!(&told[..], [(HOST, ControlMessage::PeerApprove(a))] if a.approved));

    actor.on_frame(HOST, announce(vec![member.peer_id])).await;
    actor.on_frame(HOST, key_wrap(member.peer_id)).await;
    assert_eq!(member.msg_types(), [MsgType::KeyWrap]);
    assert_eq!(
        host.msg_types(),
        [MsgType::PeerJoined, MsgType::FileAnnounceAck]
    );
}

#[tokio::test]
async fn rejected_pairings_lock_the_room_at_the_limit() {
    let mut actor = actor();
    let _host = join(&mut actor, Role::Host);
    for network in 0..RoomConfig::for_tests().max_pake_failures {
        let member = join_from(&mut actor, IpPrefix::V4(network));
        approve(&mut actor, member.peer_id, false).await;
        assert!(member.out.is_closed(), "a rejected member is disconnected");
    }
    assert!(actor.locked);
    assert_eq!(
        try_join(&mut actor, request(Role::Member)).err(),
        Some(JoinError::RoomLocked)
    );
}

fn join_from(actor: &mut RoomActor, client: IpPrefix) -> Client {
    try_join(
        actor,
        JoinRequest {
            client,
            ..request(Role::Member)
        },
    )
    .expect("join")
}

/// One network rejected again and again (a stranger who knows the code)
/// counts once, so it cannot lock the room on its own.
#[tokio::test]
async fn failures_from_one_network_count_once() {
    let mut actor = actor();
    let _host = join(&mut actor, Role::Host);
    for _ in 0..RoomConfig::for_tests().max_pake_failures * 2 {
        let member = join(&mut actor, Role::Member);
        approve(&mut actor, member.peer_id, false).await;
    }
    assert!(!actor.locked);
}

#[tokio::test]
async fn unlocking_forgives_past_failures() {
    let mut actor = actor();
    let _host = join(&mut actor, Role::Host);
    let limit = RoomConfig::for_tests().max_pake_failures;
    for network in 0..limit {
        let member = join_from(&mut actor, IpPrefix::V4(network));
        approve(&mut actor, member.peer_id, false).await;
    }
    assert!(actor.locked);
    let unlock = ControlMessage::LockRoom(LockRoom { locked: false });
    actor.on_frame(HOST, Frame::control(0, &unlock)).await;
    let member = join_from(&mut actor, IpPrefix::V4(limit));
    approve(&mut actor, member.peer_id, false).await;
    assert!(!actor.locked, "the count starts again");
}

/// A member nobody has approved yet holds no seat once its connection is
/// gone, and not past `approval_timeout` either: a stranger cannot keep the
/// room full.
#[tokio::test(start_paused = true)]
async fn pending_members_do_not_keep_their_seat() {
    let mut actor = actor();
    let mut host = join(&mut actor, Role::Host);
    let gone = join(&mut actor, Role::Member);
    host.received();
    actor.disconnect(gone.peer_id);
    assert!(!actor.peers.contains_key(&gone.peer_id));
    assert!(
        matches!(&host.messages()[..], [(0, ControlMessage::PeerLeft(l))]
        if l.reason == PeerLeftReason::Disconnected && l.grace_seconds == 0)
    );

    let waiting = join(&mut actor, Role::Member);
    let approved = join(&mut actor, Role::Member);
    approve(&mut actor, approved.peer_id, true).await;
    tokio::time::advance(RoomConfig::for_tests().approval_timeout).await;
    actor.expire(Instant::now());
    assert!(!actor.peers.contains_key(&waiting.peer_id));
    assert!(actor.peers.contains_key(&approved.peer_id));
    assert!(!actor.locked, "a timeout is not a failed pairing");
}

#[tokio::test]
async fn kick_tells_the_member_and_cancels_its_files() {
    let mut actor = actor();
    let (mut host, mut member) = host_and_member(&mut actor).await;
    actor.on_frame(member.peer_id, announce(vec![HOST])).await;
    actor.on_frame(member.peer_id, key_wrap(HOST)).await;
    host.received();
    member.received();

    let kick = ControlMessage::Kick(Kick {
        peer_id: member.peer_id,
        reason: None,
    });
    actor.on_frame(HOST, Frame::control(0, &kick)).await;

    assert_eq!(member.msg_types(), [MsgType::Kick]);
    assert!(member.out.is_closed());
    let told = host.messages();
    assert!(matches!(&told[0], (2, ControlMessage::Cancel(c)) if c.file_id == Some(FILE)));
    assert!(
        matches!(&told[1], (0, ControlMessage::PeerLeft(l)) if l.reason == PeerLeftReason::Kicked)
    );
    assert!(actor.files.is_empty());
}

#[tokio::test]
async fn members_may_not_administer_the_room() {
    let mut actor = actor();
    let (_host, mut member) = host_and_member(&mut actor).await;
    let lock = ControlMessage::LockRoom(LockRoom { locked: true });
    actor
        .on_frame(member.peer_id, Frame::control(0, &lock))
        .await;
    assert_eq!(member.error_code(), Some(ErrorCode::PolicyViolation));
    assert!(!actor.locked);
}

#[tokio::test]
async fn room_refuses_members_beyond_max_receivers() {
    let mut actor = actor_with(
        RoomConfig {
            max_receivers: 1,
            ..RoomConfig::for_tests()
        },
        RoomInit::open(),
    );
    join(&mut actor, Role::Host);
    join(&mut actor, Role::Member);
    assert_eq!(
        try_join(&mut actor, request(Role::Member)).err(),
        Some(JoinError::RoomFull)
    );
}

#[tokio::test]
async fn ping_is_answered_with_pong() {
    let mut actor = actor();
    let (_host, mut member) = host_and_member(&mut actor).await;
    let ping = ControlMessage::Ping(Ping { ts: 42 });
    actor
        .on_frame(member.peer_id, Frame::control(0, &ping))
        .await;
    let told = member.messages();
    assert!(matches!(&told[..], [(0, ControlMessage::Pong(p))] if p.ts == 42));
}

/// A stranger who knows the code may pair, but not flood the host: past
/// `max_pairing_frames` its connection is closed.
#[tokio::test]
async fn a_pending_member_cannot_flood_the_host_with_pairing_frames() {
    let mut actor = actor();
    let mut host = join(&mut actor, Role::Host);
    let member = join(&mut actor, Role::Member);
    host.received();
    let allowed = RoomConfig::for_tests().max_pairing_frames;
    for _ in 0..allowed {
        actor
            .on_frame(member.peer_id, binary(MsgType::PakeMsg, HOST))
            .await;
    }
    assert!(!member.out.is_closed());
    assert_eq!(host.received().len(), allowed as usize);

    actor
        .on_frame(member.peer_id, binary(MsgType::PakeMsg, HOST))
        .await;
    assert!(member.out.is_closed(), "one frame too many");
    assert!(host.msg_types().iter().all(|t| *t != MsgType::PakeMsg));
}

/// A pending member's pairing frame is a SPAKE2 message or a MAC: a large
/// one is refused, and the connection closed.
#[tokio::test]
async fn a_pending_member_cannot_send_large_pairing_frames() {
    let mut actor = actor();
    let mut host = join(&mut actor, Role::Host);
    let member = join(&mut actor, Role::Member);
    host.received();
    let large = Frame::new(MsgType::PakeMsg, HOST, Bytes::from(vec![1; 4096]));
    actor.on_frame(member.peer_id, large).await;
    assert!(member.out.is_closed());
    assert!(host.msg_types().iter().all(|t| *t != MsgType::PakeMsg));
}

/// Control frames are never dropped: a peer whose control lane is full is
/// stuck, and is disconnected rather than silently missing frames.
#[tokio::test]
async fn a_peer_whose_control_lane_is_full_is_disconnected() {
    let mut actor = actor();
    let host = join(&mut actor, Role::Host);
    let mut member = join(&mut actor, Role::Member);
    approve(&mut actor, member.peer_id, true).await;
    member.received();
    // Nobody drains the host's queue.
    for _ in 0..1000 {
        actor
            .on_frame(member.peer_id, binary(MsgType::KeyConfirm, HOST))
            .await;
    }
    assert!(host.out.is_closed(), "the stuck host is disconnected");
}
