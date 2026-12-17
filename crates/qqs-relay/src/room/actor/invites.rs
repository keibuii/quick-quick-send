//! Per-person invites and the shared room code (ADR-0008,
//! docs/design/02-room-model.md, joining). The relay knows only `invite_id`;
//! the secret stays in the link's fragment.
//!
//! An invite is held by the member who joined with it, so nobody else can
//! join with it meanwhile. It is used up when the host approves that member;
//! if the member is rejected or leaves first, it can be used again.

use qqs_protocol::{ControlMessage, ErrorCode, Frame, InviteUpdate, Message};

use super::{HOST, RoomActor};
use crate::room::JoinError;

/// `invite_id` is base64url (`base64url(random(6))` in docs/security/crypto-spec.md);
/// longer ids are refused so a host cannot fill the relay's memory.
const MAX_INVITE_ID_LEN: usize = 32;

impl RoomActor {
    /// Applies the host's `INVITE_UPDATE` as a whole, or not at all.
    pub(super) fn on_invite_update(&mut self, frame: &Frame) {
        let Ok(Message::Control(ControlMessage::InviteUpdate(update))) = frame.message() else {
            return self.send_error(HOST, ErrorCode::ProtocolViolation, "bad INVITE_UPDATE");
        };
        if !update.add.iter().all(|id| is_valid_invite_id(id)) {
            return self.send_error(HOST, ErrorCode::ProtocolViolation, "bad invite_id");
        }
        if self.invites_after(&update) > self.config.max_invites as usize {
            return self.send_error(HOST, ErrorCode::RoomQuotaExceeded, "too many invites");
        }
        for id in &update.remove {
            self.invites.remove(id);
        }
        self.invites.extend(update.add);
        if let Some(shared_code) = update.shared_code {
            self.settings.shared_code = shared_code;
        }
    }

    fn invites_after(&self, update: &InviteUpdate) -> usize {
        let kept = self
            .invites
            .iter()
            .filter(|id| !update.remove.contains(id))
            .count();
        let added = update
            .add
            .iter()
            .filter(|id| !update.remove.contains(id) && !self.invites.contains(*id))
            .count();
        kept + added
    }

    /// Whether a new member may join with `invite_id` (or with the shared
    /// code when `None`).
    pub(super) fn check_invite(&self, invite_id: Option<&str>) -> Result<(), JoinError> {
        let Some(id) = invite_id else {
            return if self.settings.shared_code {
                Ok(())
            } else {
                Err(JoinError::InviteInvalid)
            };
        };
        let held = self
            .peers
            .values()
            .any(|p| p.invite_id.as_deref() == Some(id));
        if self.invites.contains(id) && !held {
            Ok(())
        } else {
            Err(JoinError::InviteInvalid)
        }
    }

    /// The host approved `peer_id`: its invite, if any, is used up.
    pub(super) fn use_invite(&mut self, peer_id: u32) {
        if let Some(id) = self.peers.get(&peer_id).and_then(|p| p.invite_id.as_ref()) {
            self.invites.remove(id);
        }
    }
}

fn is_valid_invite_id(id: &str) -> bool {
    (1..=MAX_INVITE_ID_LEN).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
