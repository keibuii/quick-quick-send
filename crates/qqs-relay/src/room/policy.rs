//! Which frames the relay accepts from whom, as one pure function
//! (docs/design/05-relay-server.md §3). Membership rules live here now;
//! `send_policy` target rules join them in the next step.

use qqs_protocol::{ErrorCode, MsgType, Role};

/// What the policy needs to know about a peer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Party {
    pub role: Role,
    /// Hosts are always approved; members after `PEER_APPROVE(true)`.
    pub approved: bool,
}

/// Why a frame is refused, sent back as `ERROR`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Denied {
    pub code: ErrorCode,
    pub reason: &'static str,
}

/// Sent only by the relay, or only before joining.
const NOT_FROM_CLIENTS: &[MsgType] = &[
    MsgType::Hello,
    MsgType::JoinRoom,
    MsgType::RoomJoined,
    MsgType::PeerJoined,
    MsgType::PeerLeft,
    MsgType::RoomClosed,
    MsgType::Pong,
    MsgType::FileAnnounceAck,
];

/// Room administration, reserved to the host.
const HOST_COMMANDS: &[MsgType] = &[
    MsgType::PeerApprove,
    MsgType::Kick,
    MsgType::LockRoom,
    MsgType::InviteUpdate,
];

/// The only traffic between the host and a member awaiting approval.
const PAIRING: &[MsgType] = &[MsgType::PakeMsg, MsgType::KeyConfirm];

/// Whether `from` may send `msg_type` addressed to `to` (`None`: the relay
/// itself or a broadcast to a file's subscribers).
pub fn check(from: Party, msg_type: MsgType, to: Option<Party>) -> Result<(), Denied> {
    if NOT_FROM_CLIENTS.contains(&msg_type) {
        return Err(denied(
            ErrorCode::ProtocolViolation,
            "message not accepted from clients",
        ));
    }
    if HOST_COMMANDS.contains(&msg_type) && from.role != Role::Host {
        return Err(denied(
            ErrorCode::PolicyViolation,
            "only the host may send this",
        ));
    }
    if !from.approved && !is_pairing_with_host(msg_type, to) && msg_type != MsgType::Ping {
        return Err(denied(
            ErrorCode::PolicyViolation,
            "not approved by the host yet",
        ));
    }
    if let Some(to) = to
        && !to.approved
        && !PAIRING.contains(&msg_type)
        && msg_type != MsgType::PeerApprove
    {
        return Err(denied(
            ErrorCode::PolicyViolation,
            "peer not approved by the host yet",
        ));
    }
    Ok(())
}

fn is_pairing_with_host(msg_type: MsgType, to: Option<Party>) -> bool {
    PAIRING.contains(&msg_type) && to.is_some_and(|p| p.role == Role::Host)
}

const fn denied(code: ErrorCode, reason: &'static str) -> Denied {
    Denied { code, reason }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: Party = Party {
        role: Role::Host,
        approved: true,
    };
    const MEMBER: Party = Party {
        role: Role::Member,
        approved: true,
    };
    const PENDING: Party = Party {
        role: Role::Member,
        approved: false,
    };

    fn code(r: Result<(), Denied>) -> Option<ErrorCode> {
        r.err().map(|d| d.code)
    }

    #[test]
    fn pending_member_may_only_pair_with_the_host() {
        assert!(check(PENDING, MsgType::PakeMsg, Some(HOST)).is_ok());
        assert!(check(PENDING, MsgType::KeyConfirm, Some(HOST)).is_ok());
        assert!(check(PENDING, MsgType::Ping, None).is_ok());
        assert!(check(PENDING, MsgType::PakeMsg, Some(MEMBER)).is_err());
        for msg in [
            MsgType::FileAnnounce,
            MsgType::FileAccept,
            MsgType::DataChunk,
        ] {
            assert_eq!(
                code(check(PENDING, msg, Some(HOST))),
                Some(ErrorCode::PolicyViolation)
            );
        }
    }

    #[test]
    fn nothing_but_pairing_reaches_a_pending_member() {
        assert!(check(HOST, MsgType::PakeMsg, Some(PENDING)).is_ok());
        assert!(check(HOST, MsgType::PeerApprove, Some(PENDING)).is_ok());
        for msg in [MsgType::Manifest, MsgType::KeyWrap, MsgType::DataChunk] {
            assert_eq!(
                code(check(HOST, msg, Some(PENDING))),
                Some(ErrorCode::PolicyViolation)
            );
        }
        assert!(check(HOST, MsgType::KeyWrap, Some(MEMBER)).is_ok());
    }

    #[test]
    fn room_commands_are_host_only() {
        for msg in HOST_COMMANDS {
            assert!(check(HOST, *msg, None).is_ok(), "{msg:?}");
            assert_eq!(
                code(check(MEMBER, *msg, None)),
                Some(ErrorCode::PolicyViolation)
            );
        }
    }

    #[test]
    fn relay_messages_are_refused_from_clients() {
        for msg in NOT_FROM_CLIENTS {
            assert_eq!(
                code(check(HOST, *msg, None)),
                Some(ErrorCode::ProtocolViolation)
            );
        }
    }
}
