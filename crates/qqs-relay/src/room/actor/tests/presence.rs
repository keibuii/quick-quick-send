//! Who hears about whom: leaving, and the host being away and back.

use tokio::sync::oneshot;

use super::*;

/// Joins as a connection does, `ROOM_JOINED` included.
fn enter(actor: &mut RoomActor, request: JoinRequest) -> Client {
    let (out, rx) = outbound::channel(1 << 20);
    let joined = actor.enter(request, out.clone()).expect("join");
    Client {
        peer_id: joined.peer_id,
        conn: joined.conn,
        session_token: joined.session_token,
        out,
        rx,
    }
}

fn back(client: &Client, role: Role) -> JoinRequest {
    JoinRequest {
        session_token: Some(client.session_token.clone()),
        ..request(role)
    }
}

fn leave() -> Frame {
    Frame::control(0, &ControlMessage::LeaveRoom(LeaveRoom {}))
}

#[tokio::test]
async fn leaving_frees_the_seat_at_once() {
    let config = RoomConfig {
        max_receivers: 1,
        ..RoomConfig::for_tests()
    };
    let mut actor = actor_with(config, RoomInit::open());
    let (mut host, member) = host_and_member(&mut actor).await;
    actor.on_frame(member.peer_id, leave()).await;
    assert!(member.out.is_closed());
    let told = host.messages();
    assert!(matches!(&told[..], [(0, ControlMessage::PeerLeft(l))]
        if l.peer_id == member.peer_id && l.reason == PeerLeftReason::Left && l.grace_seconds == 0));
    assert!(try_join(&mut actor, request(Role::Member)).is_ok());
}

#[tokio::test]
async fn members_hear_that_the_host_is_away_and_back() {
    let mut actor = actor();
    let (host, mut member) = host_and_member(&mut actor).await;
    actor.disconnect(HOST);
    let told = member.messages();
    assert!(matches!(&told[..], [(0, ControlMessage::PeerLeft(l))]
        if l.peer_id == HOST && l.grace_seconds > 0));

    let mut newcomer = enter(&mut actor, request(Role::Member));
    assert_eq!(
        newcomer.msg_types(),
        [MsgType::RoomJoined, MsgType::PeerLeft],
        "somebody joining meanwhile hears it too"
    );

    enter(&mut actor, back(&host, Role::Host));
    for client in [&mut member, &mut newcomer] {
        let told = client.messages();
        assert!(matches!(&told[..], [(HOST, ControlMessage::PeerJoined(j))]
            if j.peer_id == HOST && j.device_name.is_empty()));
    }
}

#[tokio::test]
async fn a_returning_host_gets_the_full_picture() {
    let mut actor = actor();
    let (host, kept) = host_and_member(&mut actor).await;
    let gone = join(&mut actor, Role::Member);
    let away = join(&mut actor, Role::Member);
    // Approved: only approved members keep their seat while disconnected.
    approve(&mut actor, away.peer_id, true).await;
    actor.disconnect(HOST);
    actor.on_frame(gone.peer_id, leave()).await;
    actor.disconnect(away.peer_id);
    let waiting = join(&mut actor, Role::Member);

    let mut host = enter(&mut actor, back(&host, Role::Host));
    let told = host.messages();
    let [(_, ControlMessage::RoomJoined(joined)), rest @ ..] = &told[..] else {
        panic!("ROOM_JOINED comes first: {told:?}");
    };
    let seated = vec![kept.peer_id, away.peer_id, waiting.peer_id];
    assert_eq!(joined.members, Some(seated));
    assert!(
        matches!(rest, [
            (_, ControlMessage::PeerJoined(a)),
            (_, ControlMessage::PeerLeft(b)),
            (_, ControlMessage::PeerJoined(c)),
        ] if a.peer_id == kept.peer_id
            && b.peer_id == away.peer_id && b.grace_seconds > 0
            && c.peer_id == waiting.peer_id && c.device_name == "device"),
        "{rest:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn only_a_host_nobody_has_joined_is_told_when_the_room_closes() {
    let init = RoomInit {
        idle_deadline: Some(Instant::now() + Duration::from_secs(900)),
        ..RoomInit::open()
    };
    let mut actor = actor_with(RoomConfig::for_tests(), init);
    let idle_left = |client: &mut Client| match &client.messages()[..] {
        [(_, ControlMessage::RoomJoined(joined)), ..] => joined.idle_seconds_left,
        told => panic!("ROOM_JOINED comes first: {told:?}"),
    };
    let mut host = enter(&mut actor, request(Role::Host));
    assert_eq!(idle_left(&mut host), Some(900));
    tokio::time::advance(Duration::from_secs(60)).await;
    let mut host = enter(&mut actor, back(&host, Role::Host));
    assert_eq!(idle_left(&mut host), Some(840));

    let mut member = enter(&mut actor, request(Role::Member));
    assert_eq!(idle_left(&mut member), None);
    let mut host = enter(&mut actor, back(&host, Role::Host));
    assert_eq!(
        idle_left(&mut host),
        Some(840),
        "until the host lets someone in"
    );
    approve(&mut actor, member.peer_id, true).await;
    let mut host = enter(&mut actor, back(&host, Role::Host));
    assert_eq!(idle_left(&mut host), None);
}

#[tokio::test(start_paused = true)]
async fn checking_a_seat_does_not_keep_it() {
    let mut actor = actor();
    let (_host, member) = host_and_member(&mut actor).await;
    actor.disconnect(member.peer_id);
    assert!(holds_seat(&mut actor, &member).await);
    tokio::time::advance(Duration::from_secs(61)).await;
    actor.expire(Instant::now());
    assert!(!holds_seat(&mut actor, &member).await);
}

async fn holds_seat(actor: &mut RoomActor, client: &Client) -> bool {
    let (reply, answer) = oneshot::channel();
    let session_token = client.session_token.clone();
    actor
        .handle(RoomCmd::CheckSeat {
            session_token,
            reply,
        })
        .await;
    answer.await.expect("an answer")
}
