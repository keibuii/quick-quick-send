//! Who is told that somebody came, went or is away. The host hears about
//! every member; members hear about the host only. Whatever was sent to a dead
//! connection is lost, so the host gets the full picture on every join.

use qqs_protocol::{ControlMessage, Frame, PeerJoined, PeerLeft, PeerLeftReason, Role};
use tokio::time::Instant;

use super::peer::Peer;
use super::{HOST, RoomActor};

impl RoomActor {
    /// Members holding a seat, for the host's `ROOM_JOINED`: anyone else it
    /// remembers is gone.
    pub(super) fn member_ids(&self) -> Vec<u32> {
        let mut ids: Vec<u32> = self
            .peers
            .iter()
            .filter(|(_, p)| p.role == Role::Member)
            .map(|(&id, _)| id)
            .collect();
        ids.sort_unstable();
        ids
    }

    /// `peer_id` was just greeted: tell it, and those it concerns, who is there.
    pub(super) fn introduce(&self, peer_id: u32) {
        if peer_id != HOST {
            if let Some(grace_seconds) = self.peers.get(&HOST).and_then(away_for) {
                self.tell_left(peer_id, HOST, PeerLeftReason::Disconnected, grace_seconds);
            }
            return;
        }
        for member in self.member_ids() {
            match self.peers.get(&member).and_then(away_for) {
                Some(grace_seconds) => {
                    self.tell_left(HOST, member, PeerLeftReason::Disconnected, grace_seconds);
                }
                // The host first: the member may start pairing at once.
                None => {
                    self.tell_joined(HOST, member, true);
                    self.tell_joined(member, HOST, true);
                }
            }
        }
    }

    /// `peer_id` lost its connection and keeps its seat for a while.
    pub(super) fn tell_away(&self, peer_id: u32) {
        let Some(grace_seconds) = self.peers.get(&peer_id).and_then(away_for) else {
            return;
        };
        let audience = if peer_id == HOST {
            self.member_ids()
        } else {
            vec![HOST]
        };
        for to in audience {
            self.tell_left(to, peer_id, PeerLeftReason::Disconnected, grace_seconds);
        }
    }

    pub(super) fn tell_joined(&self, to: u32, peer_id: u32, reconnect: bool) {
        let Some(peer) = self.peers.get(&peer_id) else {
            return;
        };
        let device_name = match peer.role {
            // A member awaiting approval may be a stranger.
            Role::Host => String::new(),
            Role::Member => peer.device_name.clone(),
        };
        let msg = ControlMessage::PeerJoined(PeerJoined {
            peer_id,
            device_name,
            invite_id: peer.invite_id.clone(),
            reconnect,
        });
        self.send_control(to, &Frame::control(peer_id, &msg));
    }

    /// `grace_seconds` 0: the seat is gone.
    pub(super) fn tell_left(
        &self,
        to: u32,
        peer_id: u32,
        reason: PeerLeftReason,
        grace_seconds: u32,
    ) {
        let msg = ControlMessage::PeerLeft(PeerLeft {
            peer_id,
            reason,
            grace_seconds,
        });
        self.send_control(to, &Frame::control(0, &msg));
    }
}

/// Seconds a disconnected peer still keeps its seat, rounded up because 0
/// means it is gone; `None` while connected.
fn away_for(peer: &Peer) -> Option<u32> {
    let left = peer
        .grace_deadline?
        .saturating_duration_since(Instant::now());
    let seconds = left.as_millis().div_ceil(1000).max(1);
    Some(u32::try_from(seconds).unwrap_or(u32::MAX))
}
