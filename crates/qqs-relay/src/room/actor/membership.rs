//! Joining, reconnecting, approval, kick, lock, grace periods and closing
//! (docs/design/02-room-model.md, room and member lifecycles).

use qqs_protocol::{
    ControlMessage, Frame, Message, PeerLeftReason, Role, RoomClosed, RoomClosedReason, RoomJoined,
};
use tokio::time::Instant;

use super::peer::Peer;
use super::{HOST, RoomActor};
use crate::outbound::Outbound;
use crate::quota::{IpPrefix, Ipv6Blocks};
use crate::room::limits::whole_seconds;
use crate::room::{ConnId, JoinError, JoinRequest, Joined, Token};

/// A member's `PAKE_MSG` is at most 33 bytes and `KEY_CONFIRM` 32 (crypto-spec §3);
/// the slack leaves room for the pairing to grow without a relay change.
const PAIRING_PAYLOAD_MAX: usize = 64;

impl RoomActor {
    /// Seats a connection and greets it. The actor sends `ROOM_JOINED` itself:
    /// once seated, frames from other peers reach the connection, and
    /// `ROOM_JOINED` must come before any of them.
    pub(super) fn enter(
        &mut self,
        request: JoinRequest,
        out: Outbound,
    ) -> Result<Joined, JoinError> {
        let joined = self.join(request, out)?;
        let greeting = ControlMessage::RoomJoined(RoomJoined {
            peer_id: joined.peer_id,
            session_token: joined.session_token.clone(),
            limits: joined.limits.clone(),
            send_policy: joined.send_policy,
            members: (joined.peer_id == HOST).then(|| self.member_ids()),
            idle_seconds_left: self.idle_seconds_left(joined.peer_id),
        });
        self.send_control(joined.peer_id, &Frame::control(0, &greeting));
        self.introduce(joined.peer_id);
        Ok(joined)
    }

    /// For the host, who is the one to bring somebody in.
    fn idle_seconds_left(&self, peer_id: u32) -> Option<u32> {
        let deadline = self.idle_deadline.filter(|_| peer_id == HOST)?;
        Some(whole_seconds(deadline - Instant::now()))
    }

    pub(super) fn holds_seat(&self, session_token: &str) -> bool {
        self.peers
            .values()
            .any(|p| p.session_token.matches(session_token))
    }

    pub(super) fn join(
        &mut self,
        request: JoinRequest,
        out: Outbound,
    ) -> Result<Joined, JoinError> {
        if let Some(token) = &request.session_token {
            return self.rejoin(&request, token, out);
        }
        match request.role {
            Role::Host => self.join_host(request, out),
            Role::Member => self.join_member(request, out),
        }
    }

    fn join_host(&mut self, request: JoinRequest, out: Outbound) -> Result<Joined, JoinError> {
        self.check_host_token(request.host_token.as_deref())?;
        if self.peers.contains_key(&HOST) {
            return Err(JoinError::HostTaken);
        }
        self.seat(HOST, request, out)
    }

    fn join_member(&mut self, request: JoinRequest, out: Outbound) -> Result<Joined, JoinError> {
        if self.locked {
            return Err(JoinError::RoomLocked);
        }
        self.check_invite(request.invite_id.as_deref())?;
        let members = self
            .peers
            .values()
            .filter(|p| p.role == Role::Member)
            .count();
        if members >= self.config.max_receivers as usize {
            return Err(JoinError::RoomFull);
        }
        let peer_id = self.next_peer;
        self.next_peer += 1;
        let joined = self.seat(peer_id, request, out)?;
        if let Some(peer) = self.peers.get_mut(&peer_id) {
            peer.approval_deadline = Some(Instant::now() + self.config.approval_timeout);
        }
        self.tell_joined(HOST, peer_id, false);
        Ok(joined)
    }

    /// Reattaches a peer by its `session_token`: same `peer_id`, approval and
    /// subscriptions. Allowed in a locked room.
    fn rejoin(
        &mut self,
        request: &JoinRequest,
        token: &str,
        out: Outbound,
    ) -> Result<Joined, JoinError> {
        if request.role == Role::Host {
            self.check_host_token(request.host_token.as_deref())?;
        }
        let peer_id = self
            .peers
            .iter()
            .find(|(_, p)| p.role == request.role && p.session_token.matches(token))
            .map(|(&id, _)| id)
            .ok_or(JoinError::UnknownSession)?;
        let conn = self.new_conn();
        if let Some(peer) = self.peers.get_mut(&peer_id) {
            peer.reattach(out, conn);
            peer.device_name.clone_from(&request.device_name);
        }
        if request.role == Role::Member {
            self.tell_joined(HOST, peer_id, true);
        }
        Ok(self.joined(peer_id, conn))
    }

    fn check_host_token(&self, presented: Option<&str>) -> Result<(), JoinError> {
        match &self.host_token {
            None => Ok(()),
            Some(token) if presented.is_some_and(|p| token.matches(p)) => Ok(()),
            Some(_) => Err(JoinError::BadHostToken),
        }
    }

    fn seat(
        &mut self,
        peer_id: u32,
        request: JoinRequest,
        out: Outbound,
    ) -> Result<Joined, JoinError> {
        let token = Token::generate().map_err(|err| {
            tracing::error!(%err, "cannot issue a session_token");
            JoinError::Unavailable
        })?;
        let conn = self.new_conn();
        let JoinRequest {
            role,
            device_name,
            client,
            invite_id,
            ..
        } = request;
        let mut peer = Peer::new(role, device_name, client, out, conn, token);
        peer.invite_id = invite_id;
        self.peers.insert(peer_id, peer);
        Ok(self.joined(peer_id, conn))
    }

    fn new_conn(&mut self) -> ConnId {
        self.next_conn += 1;
        ConnId(self.next_conn)
    }

    fn joined(&self, peer_id: u32, conn: ConnId) -> Joined {
        let session_token = self
            .peers
            .get(&peer_id)
            .map(|p| p.session_token.encode())
            .unwrap_or_default();
        Joined {
            peer_id,
            conn,
            session_token,
            send_policy: self.settings.send_policy,
            limits: self.config.limits(self.mode),
        }
    }

    /// The connection dropped: keep the seat for `disconnect_grace`, unless
    /// the host never approved the member (it pairs again from the start).
    pub(super) fn disconnect(&mut self, peer_id: u32) {
        let grace = self.config.disconnect_grace;
        let Some(peer) = self.peers.get_mut(&peer_id) else {
            return;
        };
        if !peer.approved {
            return self.remove_member(peer_id, Some(PeerLeftReason::Disconnected));
        }
        peer.grace_deadline = Some(Instant::now() + grace);
        // Ends the writer now; the seat would otherwise keep the dead socket open.
        peer.out.close();
        self.tell_away(peer_id);
    }

    /// Whether a pairing frame from `from` may go on. Before approval anyone
    /// who knows the code can send them, so they are bounded in size and
    /// number; past either bound the sender's connection is closed.
    pub(super) fn pairing_frame_allowed(&mut self, from: u32, frame: &Frame) -> bool {
        let max_frames = self.config.max_pairing_frames;
        let Some(peer) = self.peers.get_mut(&from) else {
            return false;
        };
        if peer.approved {
            return true;
        }
        peer.pairing_frames += 1;
        let ok = peer.pairing_frames <= max_frames && frame.payload.len() <= PAIRING_PAYLOAD_MAX;
        if !ok {
            tracing::debug!(
                room = self.log_id,
                peer = from,
                "pairing flood, disconnecting"
            );
            peer.out.close();
        }
        ok
    }

    /// `PEER_APPROVE` from the host; header `peer_id` names the member.
    pub(super) fn on_approve(&mut self, frame: &Frame) {
        let Ok(Message::Control(ControlMessage::PeerApprove(approve))) = frame.message() else {
            return;
        };
        let member = frame.peer_id;
        let Some(peer) = self.peers.get_mut(&member) else {
            return;
        };
        if peer.role != Role::Member {
            return;
        }
        let was_pending = !peer.approved;
        let client = peer.client;
        peer.approved = approve.approved;
        peer.approval_deadline = None;
        self.forward(HOST, frame);
        if approve.approved {
            // Only someone the host let in keeps the room from expiring:
            // a stranger who knows the code must not.
            self.idle_deadline = None;
            self.use_invite(member);
        } else {
            self.remove_member(member, None);
            if was_pending {
                self.record_pairing_failure(client);
            }
        }
    }

    /// `KICK`: the member is told, disconnected and loses its files.
    pub(super) fn on_kick(&mut self, frame: &Frame) {
        let Ok(Message::Control(ControlMessage::Kick(kick))) = frame.message() else {
            return;
        };
        let member = kick.peer_id;
        let Some(peer) = self.peers.get(&member) else {
            return;
        };
        if peer.role != Role::Member {
            return;
        }
        let was_pending = !peer.approved;
        let client = peer.client;
        self.send_control(member, &frame.with_peer_id(HOST));
        self.remove_member(member, Some(PeerLeftReason::Kicked));
        if was_pending {
            self.record_pairing_failure(client);
        }
    }

    /// Unlocking also forgives past failures, so the next one does not lock
    /// the room again at once.
    pub(super) fn on_lock(&mut self, frame: &Frame) {
        if let Ok(Message::Control(ControlMessage::LockRoom(lock))) = frame.message() {
            self.locked = lock.locked;
            if !lock.locked {
                self.failed_networks.clear();
            }
        }
    }

    /// A member that never got approved was turned away: likely a wrong PIN.
    /// Once `max_pake_failures` networks were turned away the room stops
    /// admitting anyone new. Counting networks, not attempts, keeps one
    /// stranger who knows the room code from locking everyone out.
    fn record_pairing_failure(&mut self, client: IpPrefix) {
        // One subscriber may own many IPv6 networks: count its whole block.
        self.failed_networks.insert(Ipv6Blocks::widest(client));
        let failures = self.failed_networks.len();
        if failures >= self.config.max_pake_failures as usize && !self.locked {
            self.locked = true;
            tracing::info!(room = self.log_id, "room locked after failed pairings");
        }
    }

    /// Frees a seat; `reason` goes to the host unless it already knows.
    pub(super) fn remove_member(&mut self, peer_id: u32, reason: Option<PeerLeftReason>) {
        if let Some(peer) = self.peers.remove(&peer_id) {
            peer.out.close();
        }
        self.drop_peer(peer_id);
        if let Some(reason) = reason {
            self.tell_left(HOST, peer_id, reason, 0);
        }
    }

    /// Timers: idle room, room lifetime, and peers whose grace or approval
    /// deadline ran out.
    pub(super) fn expire(&mut self, now: Instant) {
        self.pacer.expire(now.into_std());
        let idle = self.idle_deadline.is_some_and(|d| d <= now);
        if idle || self.lifetime_deadline <= now {
            self.closing = Some(RoomClosedReason::Expired);
            return;
        }
        let past = |d: Option<Instant>| d.is_some_and(|d| d <= now);
        let gone: Vec<u32> = self
            .peers
            .iter()
            .filter(|(_, p)| past(p.grace_deadline) || past(p.approval_deadline))
            .map(|(&id, _)| id)
            .collect();
        for peer_id in gone {
            if peer_id == HOST {
                self.closing = Some(RoomClosedReason::HostLeft);
                return;
            }
            self.remove_member(peer_id, Some(PeerLeftReason::Disconnected));
        }
    }

    /// Tells every connected peer and ends every connection.
    pub(super) fn close(&mut self, reason: RoomClosedReason) {
        let frame = Frame::control(0, &ControlMessage::RoomClosed(RoomClosed { reason }));
        for (&peer_id, peer) in &self.peers {
            if peer.is_connected() {
                self.send_control(peer_id, &frame);
            }
            peer.out.close();
        }
    }
}
