//! Quotas on the data path: the room's upload allowance and egress, the
//! owner's network, the relay's budget, and saver-mode limits.

use std::sync::Arc;

use super::*;
use crate::quota::{
    BudgetLimits, BudgetManager, EgressPacer, IpLimits, QuotaManager, TransferCapacity,
};
use qqs_protocol::BudgetMode;

/// Host announces the test file to an approved member who holds its key.
async fn sending_room(config: RoomConfig, quotas: Quotas) -> (RoomActor, Client, Client) {
    let mut actor = actor_with_quotas(config, RoomInit::open(), quotas);
    let (mut host, mut member) = host_and_member(&mut actor).await;
    actor.on_frame(HOST, announce(vec![member.peer_id])).await;
    actor.on_frame(HOST, key_wrap(member.peer_id)).await;
    host.received();
    member.received();
    (actor, host, member)
}

fn stopped_with(host: &mut Client, member: &mut Client) -> Option<ErrorCode> {
    let cancelled = member.messages().into_iter().any(
        |(from, m)| matches!(m, ControlMessage::Cancel(c) if from == 0 && c.file_id == Some(FILE)),
    );
    let error = host.messages().into_iter().find_map(|(_, m)| match m {
        ControlMessage::Error(e) if e.file_id == Some(FILE) => Some(e.code),
        _ => None,
    });
    cancelled.then_some(error).flatten()
}

#[tokio::test]
async fn resends_beyond_the_allowance_stop_the_file() {
    let config = RoomConfig {
        retransmit_allowance: 0.0,
        ..RoomConfig::for_tests()
    };
    let (mut actor, mut host, mut member) = sending_room(config, Quotas::unlimited()).await;
    actor.on_frame(HOST, data_chunk()).await;
    assert_eq!(
        member.data_frames(),
        1,
        "the first send is within the allowance"
    );
    actor.on_frame(HOST, data_chunk()).await;
    assert_eq!(
        stopped_with(&mut host, &mut member),
        Some(ErrorCode::RoomQuotaExceeded)
    );
    assert!(actor.files[&FILE].subscribers.is_empty());
}

/// A target that accepts after the broadcast needs the whole file again.
#[tokio::test]
async fn every_target_may_need_its_own_copy() {
    let config = RoomConfig {
        retransmit_allowance: 0.0,
        ..RoomConfig::for_tests()
    };
    let mut actor = actor_with(config, RoomInit::open());
    let (mut host, mut early) = host_and_member(&mut actor).await;
    let mut late = join(&mut actor, Role::Member);
    approve(&mut actor, late.peer_id, true).await;
    let targets = vec![early.peer_id, late.peer_id];
    actor.on_frame(HOST, announce(targets)).await;
    actor.on_frame(HOST, key_wrap(early.peer_id)).await;
    actor.on_frame(HOST, data_chunk()).await;
    assert_eq!(early.data_frames(), 1);

    actor.on_frame(HOST, key_wrap(late.peer_id)).await;
    actor
        .on_frame(HOST, data_chunk().with_peer_id(late.peer_id))
        .await;
    assert_eq!(late.data_frames(), 1, "the second copy is for the late one");
    assert_eq!(host.error_code(), None);

    actor.on_frame(HOST, data_chunk()).await;
    assert_eq!(
        stopped_with(&mut host, &mut early),
        Some(ErrorCode::RoomQuotaExceeded),
        "a third copy is too many for two targets"
    );
}

#[tokio::test]
async fn room_egress_is_capped() {
    let config = RoomConfig {
        max_room_egress: 1,
        ..RoomConfig::for_tests()
    };
    let (mut actor, mut host, mut member) = sending_room(config, Quotas::unlimited()).await;
    actor.on_frame(HOST, data_chunk()).await;
    assert_eq!(
        stopped_with(&mut host, &mut member),
        Some(ErrorCode::RoomQuotaExceeded)
    );
}

#[tokio::test]
async fn egress_counts_against_the_owner_network_and_the_budget() {
    let quotas = Quotas {
        per_ip: Arc::new(QuotaManager::new(IpLimits {
            // Room for the control frames too, which also count.
            daily_egress: 1000,
            ..IpLimits::unlimited()
        })),
        budget: Arc::new(BudgetManager::new(BudgetLimits {
            daily_egress: 1 << 20,
            monthly_egress: 1 << 30,
            soft_threshold: 0.8,
            hard_threshold: 1.0,
            billing_cycle_day: 1,
            timezone: jiff::tz::TimeZone::UTC,
        })),
        ..Quotas::unlimited()
    };
    let budget = quotas.budget.clone();
    // Resends are allowed here, so only the network's egress can stop the file.
    let config = RoomConfig {
        retransmit_allowance: 100.0,
        ..RoomConfig::for_tests()
    };
    let (mut actor, mut host, mut member) = sending_room(config, quotas).await;
    actor.on_frame(HOST, data_chunk()).await;
    assert_eq!(member.data_frames(), 1);
    assert!(budget.used().0 > 0);
    for _ in 0..20 {
        actor.on_frame(HOST, data_chunk()).await;
    }
    assert_eq!(
        stopped_with(&mut host, &mut member),
        Some(ErrorCode::IpQuotaExceeded)
    );
}

#[tokio::test]
async fn announce_is_held_to_the_network_daily_upload() {
    let quotas = Quotas {
        per_ip: Arc::new(QuotaManager::new(IpLimits {
            daily_upload: 15,
            ..IpLimits::unlimited()
        })),
        ..Quotas::unlimited()
    };
    let mut actor = actor_with_quotas(RoomConfig::for_tests(), RoomInit::open(), quotas);
    let (mut host, member) = host_and_member(&mut actor).await;
    actor
        .on_frame(HOST, announce_file(FILE, 10, vec![member.peer_id]))
        .await;
    assert_eq!(host.announce_ack(), Some((true, None)));
    let other = FileId([2; 16]);
    actor
        .on_frame(HOST, announce_file(other, 10, vec![member.peer_id]))
        .await;
    assert_eq!(
        host.announce_ack(),
        Some((false, Some(ErrorCode::IpQuotaExceeded)))
    );
}

#[tokio::test]
async fn saver_rooms_tell_clients_their_limits() {
    let init = RoomInit {
        mode: BudgetMode::Saver,
        ..RoomInit::open()
    };
    let mut actor = actor_with(RoomConfig::for_tests(), init);
    let (out, _rx) = outbound::channel(1 << 20);
    let joined = actor.join(request(Role::Host), out).expect("host");
    assert_eq!(joined.limits.mode, BudgetMode::Saver);
}

#[tokio::test(start_paused = true)]
async fn paced_room_delivers_everything_at_its_rate() {
    const BYTES_PER_SEC: u64 = 1000;
    let quotas = Quotas {
        egress: Arc::new(EgressPacer::new(BYTES_PER_SEC, BYTES_PER_SEC)),
        ..Quotas::unlimited()
    };
    let config = RoomConfig {
        retransmit_allowance: 100.0,
        ..RoomConfig::for_tests()
    };
    let (mut actor, _host, mut member) = sending_room(config, quotas).await;
    let wire_len = data_chunk().to_bytes().len() as u64;
    let chunks = 20;
    let start = tokio::time::Instant::now();
    for _ in 0..chunks {
        actor.on_frame(HOST, data_chunk()).await;
    }
    actor.flush_paced().await;
    assert_eq!(member.data_frames(), chunks, "pacing delays, never drops");
    // A new room starts with no saved credit: every byte goes at the rate.
    let expected = wire_len * chunks as u64 * 1000 / BYTES_PER_SEC;
    let elapsed = start.elapsed().as_millis() as u64;
    assert!(
        elapsed.abs_diff(expected) <= 1,
        "{elapsed} ms vs {expected} ms"
    );
}

/// Pacing holds chunks back, never the room: control is answered at once.
#[tokio::test(start_paused = true)]
async fn a_paced_room_answers_control_while_chunks_wait() {
    const BYTES_PER_SEC: u64 = 1000;
    let quotas = Quotas {
        egress: Arc::new(EgressPacer::new(BYTES_PER_SEC, BYTES_PER_SEC)),
        ..Quotas::unlimited()
    };
    let config = RoomConfig {
        retransmit_allowance: 100.0,
        ..RoomConfig::for_tests()
    };
    let (mut actor, _host, mut member) = sending_room(config, quotas).await;
    let start = tokio::time::Instant::now();
    for _ in 0..5 {
        actor.on_frame(HOST, data_chunk()).await;
    }
    let ping = Frame::control(0, &ControlMessage::Ping(Ping { ts: 7 }));
    actor.on_frame(member.peer_id, ping).await;
    assert_eq!(
        start.elapsed(),
        Duration::ZERO,
        "the actor waited for pacing"
    );
    assert_eq!(member.msg_types(), [MsgType::Pong]);
    actor.flush_paced().await;
    assert_eq!(member.data_frames(), 5, "every held-back chunk goes out");
}

/// `FILE_DONE` waits behind its owner's held-back chunks: receivers ask for
/// what they lack soon after it, which would resend chunks still on the way.
#[tokio::test(start_paused = true)]
async fn file_done_follows_the_owners_held_back_chunks() {
    let quotas = Quotas {
        egress: Arc::new(EgressPacer::new(1000, 1000)),
        ..Quotas::unlimited()
    };
    let config = RoomConfig {
        retransmit_allowance: 100.0,
        ..RoomConfig::for_tests()
    };
    let (mut actor, _host, mut member) = sending_room(config, quotas).await;
    for _ in 0..3 {
        actor.on_frame(HOST, data_chunk()).await;
    }
    actor.on_frame(HOST, file_done(FILE)).await;
    assert!(
        !member.msg_types().contains(&MsgType::FileDone),
        "FILE_DONE overtook the chunks"
    );
    // Up to the last chunk's turn, FILE_DONE is still held.
    while let Some(due) = actor.paced.next_due() {
        assert!(!member.msg_types().contains(&MsgType::FileDone));
        tokio::time::sleep_until(due).await;
        actor.release_paced();
    }
    assert!(member.msg_types().contains(&MsgType::FileDone));
}

/// Control may overtake held-back chunks: those of a file cancelled
/// meanwhile are dropped, not sent.
#[tokio::test(start_paused = true)]
async fn held_back_chunks_of_a_cancelled_file_are_dropped() {
    let quotas = Quotas {
        egress: Arc::new(EgressPacer::new(1000, 1000)),
        ..Quotas::unlimited()
    };
    let config = RoomConfig {
        retransmit_allowance: 100.0,
        ..RoomConfig::for_tests()
    };
    let (mut actor, _host, mut member) = sending_room(config, quotas).await;
    for _ in 0..3 {
        actor.on_frame(HOST, data_chunk()).await;
    }
    let cancel = ControlMessage::Cancel(qqs_protocol::Cancel {
        file_id: Some(FILE),
        reason: "user".into(),
    });
    actor.on_frame(HOST, Frame::control(0, &cancel)).await;
    actor.flush_paced().await;
    assert_eq!(member.data_frames(), 0);
}

/// A stopped file stays stopped: a modified owner cannot subscribe its
/// targets again and keep sending past the quota.
#[tokio::test]
async fn a_stopped_file_cannot_be_restarted() {
    let config = RoomConfig {
        max_room_egress: 1,
        ..RoomConfig::for_tests()
    };
    let (mut actor, mut host, mut member) = sending_room(config, Quotas::unlimited()).await;
    actor.on_frame(HOST, data_chunk()).await;
    assert!(stopped_with(&mut host, &mut member).is_some());
    member.data_frames();

    actor.on_frame(HOST, key_wrap(member.peer_id)).await;
    assert_eq!(host.error_code(), Some(ErrorCode::ProtocolViolation));
    assert!(member.received().is_empty(), "no KEY_WRAP is forwarded");
    actor.on_frame(HOST, data_chunk()).await;
    assert_eq!(member.data_frames(), 0, "no data after the stop");
    assert_eq!(host.error_code(), None, "it may have been on its way");
}

/// The owner's own `CANCEL` also ends the file for good.
#[tokio::test]
async fn a_cancelled_file_cannot_be_restarted() {
    let (mut actor, mut host, mut member) =
        sending_room(RoomConfig::for_tests(), Quotas::unlimited()).await;
    let cancel = ControlMessage::Cancel(qqs_protocol::Cancel {
        file_id: Some(FILE),
        reason: "user".into(),
    });
    actor.on_frame(HOST, Frame::control(0, &cancel)).await;
    member.received();

    actor.on_frame(HOST, key_wrap(member.peer_id)).await;
    actor.on_frame(HOST, data_chunk()).await;
    assert_eq!(member.data_frames(), 0);
    assert_eq!(host.error_code(), Some(ErrorCode::ProtocolViolation));
}

/// Two rooms on a relay that moves data for one room at a time.
async fn rooms_sharing(transfers: TransferCapacity) -> [(RoomActor, Client, Client); 2] {
    let quotas = Quotas {
        transfers: Arc::new(transfers),
        ..Quotas::unlimited()
    };
    let room = || async {
        let mut actor =
            actor_with_quotas(RoomConfig::for_tests(), RoomInit::open(), quotas.clone());
        let (host, member) = host_and_member(&mut actor).await;
        (actor, host, member)
    };
    [room().await, room().await]
}

#[tokio::test]
async fn rooms_moving_data_at_once_are_capped() {
    let [(mut a, mut a_host, a_member), (mut b, mut b_host, b_member)] =
        rooms_sharing(TransferCapacity::new(1, usize::MAX)).await;
    a.on_frame(HOST, announce(vec![a_member.peer_id])).await;
    assert_eq!(a_host.announce_ack(), Some((true, None)));
    b.on_frame(HOST, announce(vec![b_member.peer_id])).await;
    assert_eq!(
        b_host.announce_ack(),
        Some((false, Some(ErrorCode::ServerBusy)))
    );

    a.on_frame(HOST, file_done(FILE)).await;
    // As the run loop does after every command.
    a.release_idle_transfer_slot();
    b.on_frame(HOST, announce(vec![b_member.peer_id])).await;
    assert_eq!(b_host.announce_ack(), Some((true, None)));
}

#[tokio::test]
async fn a_full_relay_buffer_refuses_new_transfers() {
    let [(mut a, _a_host, a_member), (mut b, mut b_host, b_member)] =
        rooms_sharing(TransferCapacity::new(10, 1)).await;
    a.on_frame(HOST, announce(vec![a_member.peer_id])).await;
    a.on_frame(HOST, key_wrap(a_member.peer_id)).await;
    a.on_frame(HOST, data_chunk()).await;
    b.on_frame(HOST, announce(vec![b_member.peer_id])).await;
    assert_eq!(
        b_host.announce_ack(),
        Some((false, Some(ErrorCode::ServerBusy)))
    );
}
