//! Per-person invites and the shared room code.

use super::*;
use qqs_protocol::InviteUpdate;

async fn update(actor: &mut RoomActor, update: InviteUpdate) {
    let msg = ControlMessage::InviteUpdate(update);
    actor.on_frame(HOST, Frame::control(0, &msg)).await;
}

fn add(ids: &[&str]) -> InviteUpdate {
    InviteUpdate {
        add: ids.iter().map(|&id| id.to_owned()).collect(),
        remove: Vec::new(),
        shared_code: None,
    }
}

fn by_invite(id: &str) -> JoinRequest {
    JoinRequest {
        invite_id: Some(id.into()),
        ..request(Role::Member)
    }
}

#[tokio::test]
async fn closed_room_admits_only_registered_invites() {
    let mut actor = actor();
    let mut host = join(&mut actor, Role::Host);
    update(
        &mut actor,
        InviteUpdate {
            shared_code: Some(false),
            ..add(&["k3Zp9q"])
        },
    )
    .await;
    assert_eq!(
        try_join(&mut actor, request(Role::Member)).err(),
        Some(JoinError::InviteInvalid)
    );
    assert_eq!(
        try_join(&mut actor, by_invite("other")).err(),
        Some(JoinError::InviteInvalid)
    );

    try_join(&mut actor, by_invite("k3Zp9q")).expect("invited");
    let told = host.messages();
    assert!(matches!(&told[..], [(_, ControlMessage::PeerJoined(j))]
        if j.invite_id.as_deref() == Some("k3Zp9q")));
    assert_eq!(
        try_join(&mut actor, by_invite("k3Zp9q")).err(),
        Some(JoinError::InviteInvalid),
        "an invite is held by the member who joined with it"
    );
}

#[tokio::test]
async fn invite_is_used_up_on_approval_and_freed_on_rejection() {
    let mut actor = actor();
    let _host = join(&mut actor, Role::Host);
    update(&mut actor, add(&["a", "b"])).await;

    let first = try_join(&mut actor, by_invite("a")).expect("invited");
    approve(&mut actor, first.peer_id, true).await;
    assert_eq!(
        try_join(&mut actor, by_invite("a")).err(),
        Some(JoinError::InviteInvalid)
    );

    let second = try_join(&mut actor, by_invite("b")).expect("invited");
    approve(&mut actor, second.peer_id, false).await;
    assert!(
        try_join(&mut actor, by_invite("b")).is_ok(),
        "a rejected join frees the invite"
    );
}

#[tokio::test]
async fn invite_updates_are_bounded_and_atomic() {
    let mut actor = actor();
    let mut host = join(&mut actor, Role::Host);
    update(&mut actor, add(&["a", "b", "c", "d"])).await;
    assert_eq!(host.error_code(), Some(ErrorCode::RoomQuotaExceeded));
    assert!(actor.invites.is_empty());

    update(&mut actor, add(&["a", "bad id"])).await;
    assert_eq!(host.error_code(), Some(ErrorCode::ProtocolViolation));
    assert!(actor.invites.is_empty());

    update(&mut actor, add(&["a", "b", "c"])).await;
    update(
        &mut actor,
        InviteUpdate {
            remove: vec!["a".into()],
            ..add(&["d"])
        },
    )
    .await;
    assert!(host.error_code().is_none());
    assert_eq!(
        try_join(&mut actor, by_invite("a")).err(),
        Some(JoinError::InviteInvalid)
    );
    assert!(try_join(&mut actor, by_invite("d")).is_ok());
}
