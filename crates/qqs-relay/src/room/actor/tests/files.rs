//! The file table: send policy and limits on `FILE_ANNOUNCE`, and routing of
//! file messages by owner and targets.

use super::*;
use qqs_protocol::{Cancel, ChunkAck, FileDone};

const OTHER: FileId = FileId([8; 16]);

fn chunk_ack(file_id: FileId, to: u32) -> Frame {
    let msg = ControlMessage::ChunkAck(ChunkAck {
        file_id,
        ranges: vec![[0, 1]],
    });
    Frame::control(to, &msg)
}

fn file_done(file_id: FileId) -> Frame {
    let mut buf = BytesMut::new();
    FileDone {
        file_id,
        sealed: Bytes::from(vec![0; 48]),
    }
    .encode(&mut buf);
    Frame::new(MsgType::FileDone, 0, buf.freeze())
}

/// Host, two approved members, queues emptied.
async fn room_of_three(actor: &mut RoomActor) -> (Client, Client, Client) {
    let (host, a) = host_and_member(actor).await;
    let mut b = join(actor, Role::Member);
    approve(actor, b.peer_id, true).await;
    b.received();
    let mut host = host;
    host.received();
    (host, a, b)
}

#[tokio::test]
async fn announce_follows_the_send_policy() {
    let mut actor = actor();
    let (_host, mut a, b) = room_of_three(&mut actor).await;
    actor.on_frame(a.peer_id, announce(vec![b.peer_id])).await;
    assert_eq!(
        a.announce_ack(),
        Some((false, Some(ErrorCode::PolicyViolation)))
    );
    actor.on_frame(a.peer_id, announce(vec![HOST, HOST])).await;
    assert_eq!(a.announce_ack(), Some((true, None)));
    assert_eq!(actor.files[&FILE].targets, [HOST], "duplicates are dropped");

    let mut host_only = actor_with(
        RoomConfig::for_tests(),
        RoomInit {
            settings: RoomSettings {
                send_policy: SendPolicy::HostOnly,
                shared_code: true,
            },
            ..RoomInit::open()
        },
    );
    let (_host, mut member) = host_and_member(&mut host_only).await;
    host_only
        .on_frame(member.peer_id, announce(vec![HOST]))
        .await;
    assert_eq!(
        member.announce_ack(),
        Some((false, Some(ErrorCode::PolicyViolation)))
    );
}

#[tokio::test]
async fn announce_is_held_to_the_file_limits() {
    let mut actor = actor();
    let (mut host, member) = host_and_member(&mut actor).await;
    let to = vec![member.peer_id];
    let limits = RoomConfig::for_tests().files;
    let cases = [
        (
            FileId([1; 16]),
            limits.max_file_size + 1,
            Some(ErrorCode::FileTooLarge),
        ),
        (FileId([2; 16]), limits.max_file_size, None),
        (FileId([2; 16]), 10, Some(ErrorCode::ProtocolViolation)),
        (
            FileId([3; 16]),
            limits.max_file_size,
            Some(ErrorCode::RoomQuotaExceeded),
        ),
        (FileId([4; 16]), 10, None),
        (FileId([5; 16]), 10, None),
        (FileId([6; 16]), 10, None),
        (FileId([7; 16]), 10, Some(ErrorCode::TooManyFiles)),
    ];
    for (file_id, size, refusal) in cases {
        actor
            .on_frame(HOST, announce_file(file_id, size, to.clone()))
            .await;
        assert_eq!(
            host.announce_ack(),
            Some((refusal.is_none(), refusal)),
            "{size}"
        );
    }
}

#[tokio::test]
async fn concurrent_senders_are_capped_until_one_finishes() {
    let mut actor = actor();
    let (mut host, mut a, mut b) = room_of_three(&mut actor).await;
    actor
        .on_frame(HOST, announce_file(FILE, 10, vec![a.peer_id]))
        .await;
    actor
        .on_frame(a.peer_id, announce_file(OTHER, 10, vec![HOST]))
        .await;
    assert_eq!(a.announce_ack(), Some((true, None)));
    actor
        .on_frame(b.peer_id, announce_file(FileId([1; 16]), 10, vec![HOST]))
        .await;
    assert_eq!(b.announce_ack(), Some((false, Some(ErrorCode::ServerBusy))));

    actor.on_frame(HOST, file_done(FILE)).await;
    host.received();
    actor
        .on_frame(b.peer_id, announce_file(FileId([1; 16]), 10, vec![HOST]))
        .await;
    assert_eq!(b.announce_ack(), Some((true, None)));
}

#[tokio::test]
async fn feedback_goes_to_the_owner_from_targets_only() {
    let mut actor = actor();
    let (mut host, mut a, mut b) = room_of_three(&mut actor).await;
    actor.on_frame(HOST, announce(vec![a.peer_id])).await;
    host.received();

    actor.on_frame(a.peer_id, chunk_ack(FILE, 0)).await;
    let told = host.received();
    assert_eq!(
        (told[0].msg_type, told[0].peer_id),
        (MsgType::ChunkAck, a.peer_id)
    );

    actor.on_frame(b.peer_id, chunk_ack(FILE, 0)).await;
    assert_eq!(b.error_code(), Some(ErrorCode::PolicyViolation));
    actor.on_frame(a.peer_id, chunk_ack(OTHER, 0)).await;
    assert_eq!(a.error_code(), Some(ErrorCode::ProtocolViolation));
}

#[tokio::test]
async fn keys_and_manifests_reach_targets_only() {
    let mut actor = actor();
    let (mut host, mut a, mut b) = room_of_three(&mut actor).await;
    actor.on_frame(HOST, announce(vec![a.peer_id])).await;
    host.received();

    actor.on_frame(HOST, key_wrap(b.peer_id)).await;
    actor
        .on_frame(HOST, binary(MsgType::Manifest, b.peer_id))
        .await;
    assert!(b.received().is_empty());
    assert_eq!(host.msg_types(), [MsgType::Error, MsgType::Error]);

    actor
        .on_frame(HOST, binary(MsgType::Manifest, a.peer_id))
        .await;
    actor.on_frame(HOST, key_wrap(a.peer_id)).await;
    assert_eq!(a.msg_types(), [MsgType::Manifest, MsgType::KeyWrap]);
    assert_eq!(actor.files[&FILE].subscribers, [a.peer_id]);

    actor.on_frame(a.peer_id, key_wrap(HOST)).await;
    assert_eq!(
        a.error_code(),
        Some(ErrorCode::ProtocolViolation),
        "not the owner"
    );
}

#[tokio::test]
async fn cancel_by_owner_reaches_every_target_and_stops_the_data() {
    let mut actor = actor();
    let (mut host, mut a, mut b) = room_of_three(&mut actor).await;
    actor
        .on_frame(HOST, announce(vec![a.peer_id, b.peer_id]))
        .await;
    actor.on_frame(HOST, key_wrap(a.peer_id)).await;
    host.received();
    a.received();

    let cancel = ControlMessage::Cancel(Cancel {
        file_id: None,
        reason: "user".into(),
    });
    actor.on_frame(HOST, Frame::control(0, &cancel)).await;
    for target in [&mut a, &mut b] {
        let told = target.messages();
        assert!(
            matches!(&told[..], [(HOST, ControlMessage::Cancel(c))] if c.file_id == Some(FILE))
        );
    }
    let file = &actor.files[&FILE];
    assert!(file.subscribers.is_empty() && !file.sending);
}

#[tokio::test]
async fn cancel_by_target_unsubscribes_it() {
    let mut actor = actor();
    let (mut host, mut member) = host_and_member(&mut actor).await;
    actor.on_frame(HOST, announce(vec![member.peer_id])).await;
    actor.on_frame(HOST, key_wrap(member.peer_id)).await;
    host.received();
    member.received();

    let cancel = ControlMessage::Cancel(Cancel {
        file_id: Some(FILE),
        reason: "user".into(),
    });
    actor
        .on_frame(member.peer_id, Frame::control(HOST, &cancel))
        .await;
    assert_eq!(host.msg_types(), [MsgType::Cancel]);
    assert!(actor.files[&FILE].subscribers.is_empty());
    assert!(
        actor.files[&FILE].sending,
        "the owner may still send to others"
    );
}
