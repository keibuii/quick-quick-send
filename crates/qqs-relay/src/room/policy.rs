//! Which frames the relay accepts from whom, as pure functions
//! (docs/design/05-relay-server.md §3; send policies in
//! docs/design/02-room-model.md): [`check`] for every frame and
//! [`check_targets`] for the `targets` of a `FILE_ANNOUNCE`.

use qqs_protocol::{ErrorCode, MsgType, Role, SendPolicy};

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
    MsgType::CloseRoom,
];

/// A member ends only its own stay; the host closes the room instead.
const MEMBER_COMMANDS: &[MsgType] = &[MsgType::LeaveRoom];

/// The only traffic between the host and a member awaiting approval.
const PAIRING: &[MsgType] = &[MsgType::PakeMsg, MsgType::KeyConfirm];

/// Identity keys and the roster exist only for `mesh`.
const MESH_ONLY: &[MsgType] = &[MsgType::IdentityKey, MsgType::Roster];

/// Whether `from` may send `msg_type` addressed to `to` (`None`: the relay
/// itself or a broadcast to a file's subscribers) in a room with `policy`.
pub fn check(
    policy: SendPolicy,
    from: Party,
    msg_type: MsgType,
    to: Option<Party>,
) -> Result<(), Denied> {
    check_kind(policy, from, msg_type)?;
    check_approval(from, msg_type, to)?;
    check_addressing(policy, from, to)
}

/// Messages no client, or no member, may send in this room.
fn check_kind(policy: SendPolicy, from: Party, msg_type: MsgType) -> Result<(), Denied> {
    if policy != SendPolicy::Mesh && MESH_ONLY.contains(&msg_type) {
        return Err(denied(
            ErrorCode::PolicyNotSupported,
            "only used with send_policy mesh",
        ));
    }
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
    if MEMBER_COMMANDS.contains(&msg_type) && from.role != Role::Member {
        return Err(denied(
            ErrorCode::PolicyViolation,
            "only a member may send this",
        ));
    }
    Ok(())
}

/// Until approved, a member only pairs with the host (or leaves).
fn check_approval(from: Party, msg_type: MsgType, to: Option<Party>) -> Result<(), Denied> {
    let always = matches!(msg_type, MsgType::Ping | MsgType::LeaveRoom);
    if !from.approved && !always && !is_pairing_with_host(msg_type, to) {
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

/// Outside `mesh`, members do not see each other: one side is the host.
fn check_addressing(policy: SendPolicy, from: Party, to: Option<Party>) -> Result<(), Denied> {
    if let Some(to) = to
        && policy != SendPolicy::Mesh
        && from.role != Role::Host
        && to.role != Role::Host
    {
        return Err(denied(
            ErrorCode::PolicyViolation,
            "members cannot address each other",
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

/// Whether `owner` (`owner_id`) may announce a file for `targets`, each with
/// what the room knows of it (`None`: not in the room). The caller removes
/// duplicates.
pub fn check_targets(
    policy: SendPolicy,
    owner_id: u32,
    owner: Party,
    targets: &[(u32, Option<Party>)],
) -> Result<(), Denied> {
    match policy {
        SendPolicy::Mesh => {
            return Err(denied(
                ErrorCode::PolicyNotSupported,
                "send_policy mesh is not supported yet",
            ));
        }
        SendPolicy::HostOnly if owner.role != Role::Host => {
            return Err(denied(
                ErrorCode::PolicyViolation,
                "only the host may send files in this room",
            ));
        }
        _ => {}
    }
    for &(id, target) in targets {
        let Some(target) = target.filter(|_| id != owner_id) else {
            return Err(denied(ErrorCode::PolicyViolation, "not a valid target"));
        };
        if !target.approved {
            return Err(denied(
                ErrorCode::PolicyViolation,
                "target not approved by the host yet",
            ));
        }
        if owner.role != Role::Host && target.role != Role::Host {
            return Err(denied(
                ErrorCode::PolicyViolation,
                "members may only send files to the host",
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: SendPolicy = SendPolicy::HostAndMembers;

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
        assert!(check(P, PENDING, MsgType::PakeMsg, Some(HOST)).is_ok());
        assert!(check(P, PENDING, MsgType::KeyConfirm, Some(HOST)).is_ok());
        assert!(check(P, PENDING, MsgType::Ping, None).is_ok());
        assert!(check(P, PENDING, MsgType::PakeMsg, Some(MEMBER)).is_err());
        for msg in [
            MsgType::FileAnnounce,
            MsgType::FileAccept,
            MsgType::DataChunk,
        ] {
            assert_eq!(
                code(check(P, PENDING, msg, Some(HOST))),
                Some(ErrorCode::PolicyViolation)
            );
        }
    }

    #[test]
    fn nothing_but_pairing_reaches_a_pending_member() {
        assert!(check(P, HOST, MsgType::PakeMsg, Some(PENDING)).is_ok());
        assert!(check(P, HOST, MsgType::PeerApprove, Some(PENDING)).is_ok());
        for msg in [MsgType::Manifest, MsgType::KeyWrap, MsgType::DataChunk] {
            assert_eq!(
                code(check(P, HOST, msg, Some(PENDING))),
                Some(ErrorCode::PolicyViolation)
            );
        }
        assert!(check(P, HOST, MsgType::KeyWrap, Some(MEMBER)).is_ok());
    }

    #[test]
    fn room_commands_are_host_only() {
        for msg in HOST_COMMANDS {
            assert!(check(P, HOST, *msg, None).is_ok(), "{msg:?}");
            assert_eq!(
                code(check(P, MEMBER, *msg, None)),
                Some(ErrorCode::PolicyViolation)
            );
        }
    }

    #[test]
    fn only_members_leave_even_before_approval() {
        assert!(check(P, MEMBER, MsgType::LeaveRoom, None).is_ok());
        assert!(check(P, PENDING, MsgType::LeaveRoom, None).is_ok());
        assert_eq!(
            code(check(P, HOST, MsgType::LeaveRoom, None)),
            Some(ErrorCode::PolicyViolation)
        );
    }

    #[test]
    fn relay_messages_are_refused_from_clients() {
        for msg in NOT_FROM_CLIENTS {
            assert_eq!(
                code(check(P, HOST, *msg, None)),
                Some(ErrorCode::ProtocolViolation)
            );
        }
    }

    #[test]
    fn members_cannot_address_each_other() {
        assert_eq!(
            code(check(P, MEMBER, MsgType::PakeMsg, Some(MEMBER))),
            Some(ErrorCode::PolicyViolation)
        );
        assert!(check(P, MEMBER, MsgType::Manifest, Some(HOST)).is_ok());
        assert!(check(P, HOST, MsgType::Manifest, Some(MEMBER)).is_ok());
    }

    #[test]
    fn mesh_messages_are_not_supported() {
        assert_eq!(
            code(check(P, MEMBER, MsgType::IdentityKey, Some(HOST))),
            Some(ErrorCode::PolicyNotSupported)
        );
    }

    fn targets_code(
        policy: SendPolicy,
        owner: (u32, Party),
        targets: &[(u32, Option<Party>)],
    ) -> Option<ErrorCode> {
        code(check_targets(policy, owner.0, owner.1, targets))
    }

    #[test]
    fn host_sends_to_approved_members() {
        let host = (1, HOST);
        for policy in [SendPolicy::HostOnly, P] {
            assert_eq!(
                targets_code(policy, host, &[(2, Some(MEMBER)), (3, Some(MEMBER))]),
                None
            );
            assert_eq!(
                targets_code(policy, host, &[(2, Some(PENDING))]),
                Some(ErrorCode::PolicyViolation)
            );
            assert_eq!(
                targets_code(policy, host, &[(9, None)]),
                Some(ErrorCode::PolicyViolation)
            );
            assert_eq!(
                targets_code(policy, host, &[(1, Some(HOST))]),
                Some(ErrorCode::PolicyViolation)
            );
        }
    }

    #[test]
    fn members_send_only_to_the_host_and_only_when_allowed() {
        let member = (2, MEMBER);
        assert_eq!(targets_code(P, member, &[(1, Some(HOST))]), None);
        assert_eq!(
            targets_code(P, member, &[(3, Some(MEMBER))]),
            Some(ErrorCode::PolicyViolation)
        );
        assert_eq!(
            targets_code(SendPolicy::HostOnly, member, &[(1, Some(HOST))]),
            Some(ErrorCode::PolicyViolation)
        );
        assert_eq!(
            targets_code(SendPolicy::Mesh, member, &[(3, Some(MEMBER))]),
            Some(ErrorCode::PolicyNotSupported)
        );
    }
}
