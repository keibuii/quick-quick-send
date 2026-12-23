//! A seat in the room: one host or member, connected or within its grace period.

use qqs_protocol::Role;
use tokio::time::Instant;

use super::fanout::Flow;
use crate::outbound::Outbound;
use crate::quota::IpPrefix;
use crate::room::ConnId;
use crate::room::policy::Party;
use crate::room::token::Token;

pub(super) struct Peer {
    pub(super) role: Role,
    /// What the device calls itself; never logged.
    pub(super) device_name: String,
    /// The network it joined from; its files count against that network.
    pub(super) client: IpPrefix,
    pub(super) out: Outbound,
    /// The connection currently attached; frames from older ones are ignored.
    pub(super) conn: ConnId,
    pub(super) session_token: Token,
    /// Hosts are approved from the start; members once the host approves them.
    pub(super) approved: bool,
    /// While disconnected: the instant the seat is given up.
    pub(super) grace_deadline: Option<Instant>,
    /// Until the host approves it: the instant a member is let go.
    pub(super) approval_deadline: Option<Instant>,
    /// The per-person invite this member joined with, held until approval.
    pub(super) invite_id: Option<String>,
    /// `PAKE_MSG` / `KEY_CONFIRM` frames sent while not approved.
    pub(super) pairing_frames: u32,
    /// Control bytes the relay sent on its account while not approved.
    pub(super) pending_control: u64,
    pub(super) flow: Flow,
}

/// Leaves out the device name, which is never logged.
impl std::fmt::Debug for Peer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Peer")
            .field("role", &self.role)
            .field("conn", &self.conn)
            .field("approved", &self.approved)
            .field("connected", &self.is_connected())
            .finish_non_exhaustive()
    }
}

impl Peer {
    pub(super) fn new(
        role: Role,
        device_name: String,
        client: IpPrefix,
        out: Outbound,
        conn: ConnId,
        session_token: Token,
    ) -> Self {
        Self {
            role,
            device_name,
            client,
            out,
            conn,
            session_token,
            approved: role == Role::Host,
            grace_deadline: None,
            approval_deadline: None,
            invite_id: None,
            pairing_frames: 0,
            pending_control: 0,
            flow: Flow::default(),
        }
    }

    pub(super) fn is_connected(&self) -> bool {
        self.grace_deadline.is_none()
    }

    pub(super) fn party(&self) -> Party {
        Party {
            role: self.role,
            approved: self.approved,
        }
    }

    /// Attaches a new connection, ending the old one.
    pub(super) fn reattach(&mut self, out: Outbound, conn: ConnId) {
        self.out.close();
        self.out = out;
        self.conn = conn;
        self.grace_deadline = None;
        self.flow = Flow::default();
    }
}
