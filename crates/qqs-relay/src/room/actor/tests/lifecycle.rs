//! Reconnects, grace periods and room timers.

use tokio::sync::oneshot;

use super::*;

#[tokio::test]
async fn locked_room_still_takes_back_a_disconnected_member() {
    let mut actor = actor();
    let (mut host, member) = host_and_member(&mut actor).await;
    actor.on_lock(&Frame::control(
        0,
        &ControlMessage::LockRoom(LockRoom { locked: true }),
    ));
    actor.disconnect(member.peer_id);
    assert!(member.out.is_closed(), "the dead connection is released");
    let told = host.messages();
    assert!(matches!(&told[..], [(0, ControlMessage::PeerLeft(l))]
        if l.reason == PeerLeftReason::Disconnected && l.grace_seconds == 60));

    let back = try_join(
        &mut actor,
        JoinRequest {
            session_token: Some(member.session_token.clone()),
            ..request(Role::Member)
        },
    )
    .expect("reconnect");
    assert_eq!(back.peer_id, member.peer_id);
    assert!(
        actor.peers[&member.peer_id].approved,
        "approval survives a reconnect"
    );
    let told = host.messages();
    assert!(matches!(&told[..], [(_, ControlMessage::PeerJoined(j))] if j.reconnect));
    assert_eq!(
        try_join(
            &mut actor,
            JoinRequest {
                session_token: Some("unknown".into()),
                ..request(Role::Member)
            }
        )
        .err(),
        Some(JoinError::UnknownSession)
    );
}

#[tokio::test]
async fn frames_from_a_replaced_connection_are_ignored() {
    let mut actor = actor();
    let (mut host, member) = host_and_member(&mut actor).await;
    let back = try_join(
        &mut actor,
        JoinRequest {
            session_token: Some(member.session_token.clone()),
            ..request(Role::Member)
        },
    )
    .expect("reconnect");
    assert!(member.out.is_closed(), "the old connection is ended");
    host.received();

    let stale = RoomCmd::Frame {
        from: member.peer_id,
        conn: member.conn,
        frame: binary(MsgType::PakeMsg, HOST),
        held: None,
    };
    actor.handle(stale).await;
    assert!(host.received().is_empty());
    actor
        .handle(RoomCmd::Disconnected {
            peer: member.peer_id,
            conn: member.conn,
        })
        .await;
    assert!(actor.peers[&back.peer_id].is_connected());
}

#[tokio::test(start_paused = true)]
async fn member_seat_is_released_after_grace() {
    let mut actor = actor();
    let (mut host, member) = host_and_member(&mut actor).await;
    actor.disconnect(member.peer_id);
    host.received();
    tokio::time::advance(Duration::from_secs(61)).await;
    actor.expire(Instant::now());
    assert!(!actor.peers.contains_key(&member.peer_id));
    let told = host.messages();
    assert!(matches!(&told[..], [(0, ControlMessage::PeerLeft(l))] if l.grace_seconds == 0));
}

#[tokio::test(start_paused = true)]
async fn room_closes_when_the_host_does_not_come_back() {
    let mut actor = actor();
    let (host, mut member) = host_and_member(&mut actor).await;
    let (tx, rx) = mpsc::channel(8);
    let room = tokio::spawn(actor.run(rx));
    tx.send(RoomCmd::Disconnected {
        peer: HOST,
        conn: host.conn,
    })
    .await
    .expect("actor running");
    tokio::time::sleep(Duration::from_secs(61)).await;
    room.await.expect("actor ends");
    let told = member.messages();
    assert!(matches!(&told[..], [
        (0, ControlMessage::PeerLeft(l)),
        (0, ControlMessage::RoomClosed(c)),
    ] if l.peer_id == HOST && l.grace_seconds == 60 && c.reason == RoomClosedReason::HostLeft));
    assert!(member.out.is_closed());
}

#[tokio::test]
async fn room_closes_at_once_when_the_host_says_so() {
    let mut actor = actor();
    let (host, mut member) = host_and_member(&mut actor).await;
    let (tx, rx) = mpsc::channel(8);
    let room = tokio::spawn(actor.run(rx));
    tx.send(RoomCmd::Frame {
        from: HOST,
        conn: host.conn,
        frame: Frame::control(0, &ControlMessage::CloseRoom(CloseRoom {})),
        held: None,
    })
    .await
    .expect("actor running");
    room.await
        .expect("actor ends without waiting for any timer");
    let told = member.messages();
    assert!(matches!(&told[..], [(0, ControlMessage::RoomClosed(c))]
        if c.reason == RoomClosedReason::ClosedByHost));
    assert!(member.out.is_closed());
}

#[tokio::test(start_paused = true)]
async fn room_closes_at_max_lifetime() {
    let mut actor = actor();
    let (mut host, _member) = host_and_member(&mut actor).await;
    let (_tx, rx) = mpsc::channel(8);
    let room = tokio::spawn(actor.run(rx));
    tokio::time::sleep(RoomConfig::for_tests().max_lifetime).await;
    room.await.expect("actor ends");
    let told = host.messages();
    assert!(matches!(&told[..], [(0, ControlMessage::RoomClosed(c))]
        if c.reason == RoomClosedReason::Expired));
}

/// A member that keeps talking must not reach the host's new connection
/// before the answer to its `JOIN_ROOM`.
#[tokio::test]
async fn room_joined_is_the_first_frame_of_a_new_connection() {
    let mut actor = actor();
    let (host, member) = host_and_member(&mut actor).await;
    let (out, rx) = outbound::channel(1 << 20);
    let (reply, joined) = oneshot::channel();
    let request = JoinRequest {
        session_token: Some(host.session_token.clone()),
        ..request(Role::Host)
    };
    actor
        .handle(RoomCmd::Join {
            request,
            out: out.clone(),
            reply,
        })
        .await;
    actor
        .on_frame(member.peer_id, binary(MsgType::PakeMsg, HOST))
        .await;

    let joined = joined.await.expect("an answer").expect("reconnect");
    let mut back = Client {
        peer_id: joined.peer_id,
        conn: joined.conn,
        session_token: joined.session_token,
        out,
        rx,
    };
    assert_eq!(
        back.msg_types(),
        [MsgType::RoomJoined, MsgType::PeerJoined, MsgType::PakeMsg],
        "ROOM_JOINED comes first"
    );
}
