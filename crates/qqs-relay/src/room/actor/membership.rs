//! Joining, reconnecting, approval, kick, lock, grace periods and closing
//! (docs/design/02-room-model.md, room and member lifecycles).

use qqs_protocol::{
    ControlMessage, Frame, Message, PeerJoined, PeerLeft, PeerLeftReason, Role, RoomClosed,
    RoomClosedReason, RoomJoined,
};
use tokio::time::Instant;

use super::peer::Peer;
use super::{HOST, RoomActor};
use crate::outbound::Outbound;
use crate::quota::IpPrefix;
use crate::room::{ConnId, JoinError, JoinRequest, Joined, Token};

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
        });
        self.send_control(joined.peer_id, &Frame::control(0, &greeting));
        Ok(joined)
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
            Role::Host => self.join_host(&request, out),
            Role::Member => self.join_member(request, out),
        }
    }

    fn join_host(&mut self, request: &JoinRequest, out: Outbound) -> Result<Joined, JoinError> {
        self.check_host_token(request.host_token.as_deref())?;
        if self.peers.contains_key(&HOST) {
            return Err(JoinError::HostTaken);
        }
        self.seat(HOST, Role::Host, request.client, out)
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
        let joined = self.seat(peer_id, Role::Member, request.client, out)?;
        if let Some(peer) = self.peers.get_mut(&peer_id) {
            peer.invite_id = request.invite_id;
        }
        self.idle_deadline = None;
        self.announce_member(peer_id, request.device_name, false);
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
        }
        if request.role == Role::Member {
            self.announce_member(peer_id, request.device_name.clone(), true);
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
        role: Role,
        client: IpPrefix,
        out: Outbound,
    ) -> Result<Joined, JoinError> {
        let token = Token::generate().map_err(|err| {
            tracing::error!(%err, "cannot issue a session_token");
            JoinError::Unavailable
        })?;
        let conn = self.new_conn();
        self.peers
            .insert(peer_id, Peer::new(role, client, out, conn, token));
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

    fn announce_member(&self, peer_id: u32, device_name: String, reconnect: bool) {
        let msg = ControlMessage::PeerJoined(PeerJoined {
            peer_id,
            device_name,
            invite_id: self.peers.get(&peer_id).and_then(|p| p.invite_id.clone()),
            reconnect,
        });
        self.send_control(HOST, &Frame::control(peer_id, &msg));
    }

    /// The connection dropped: keep the seat for `disconnect_grace`.
    pub(super) fn disconnect(&mut self, peer_id: u32) {
        let grace = self.config.disconnect_grace;
        let Some(peer) = self.peers.get_mut(&peer_id) else {
            return;
        };
        peer.grace_deadline = Some(Instant::now() + grace);
        // Ends the writer now; the seat would otherwise keep the dead socket open.
        peer.out.close();
        if peer.role == Role::Member {
            let grace_seconds = u32::try_from(grace.as_secs()).unwrap_or(u32::MAX);
            self.tell_host_left(peer_id, PeerLeftReason::Disconnected, grace_seconds);
        }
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
        peer.approved = approve.approved;
        self.forward(HOST, frame);
        if approve.approved {
            self.use_invite(member);
        } else {
            self.remove_member(member, None);
            if was_pending {
                self.record_pairing_failure();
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
        self.send_control(member, &frame.with_peer_id(HOST));
        self.remove_member(member, Some(PeerLeftReason::Kicked));
        if was_pending {
            self.record_pairing_failure();
        }
    }

    pub(super) fn on_lock(&mut self, frame: &Frame) {
        if let Ok(Message::Control(ControlMessage::LockRoom(lock))) = frame.message() {
            self.locked = lock.locked;
        }
    }

    /// A member that never got approved was turned away: likely a wrong PIN.
    /// Past `max_pake_failures` the room stops admitting anyone new.
    fn record_pairing_failure(&mut self) {
        self.pake_failures += 1;
        if self.pake_failures >= self.config.max_pake_failures && !self.locked {
            self.locked = true;
            tracing::info!(room = %self.code, "room locked after failed pairings");
        }
    }

    fn remove_member(&mut self, peer_id: u32, reason: Option<PeerLeftReason>) {
        if let Some(peer) = self.peers.remove(&peer_id) {
            peer.out.close();
        }
        self.drop_peer(peer_id);
        if let Some(reason) = reason {
            self.tell_host_left(peer_id, reason, 0);
        }
    }

    fn tell_host_left(&self, peer_id: u32, reason: PeerLeftReason, grace_seconds: u32) {
        let msg = ControlMessage::PeerLeft(PeerLeft {
            peer_id,
            reason,
            grace_seconds,
        });
        self.send_control(HOST, &Frame::control(0, &msg));
    }

    /// Timers: idle room, room lifetime, and peers whose grace ran out.
    pub(super) fn expire(&mut self, now: Instant) {
        self.pacer.expire(now.into_std());
        let idle = self.idle_deadline.is_some_and(|d| d <= now);
        if idle || self.lifetime_deadline <= now {
            self.closing = Some(RoomClosedReason::Expired);
            return;
        }
        let gone: Vec<u32> = self
            .peers
            .iter()
            .filter(|(_, p)| p.grace_deadline.is_some_and(|d| d <= now))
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
