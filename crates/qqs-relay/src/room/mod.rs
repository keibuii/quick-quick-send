//! Rooms (docs/design/05-relay-server.md): the registry and one actor task per room.
//!
//! One task owns all room state. Connections send it [`RoomCmd`]s over a
//! bounded channel. Chunks waiting for the actor, or held back by egress
//! pacing, take room in its [`InboundBudget`], so they count against
//! `capacity.global_buffer`; once it is full the sender's transport stops
//! being read, which pushes back on the file owner.

mod actor;
pub(crate) mod device_name;
mod heartbeat;
mod inbound;
mod limits;
mod policy;
mod registry;
mod token;

pub use inbound::{Held, InboundBudget};
pub use limits::{FileLimits, SaverLimits};
pub use registry::{Admission, CreateError, Registry, RegistryConfig, RoomSettings, SeatState};
pub use token::Token;

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use qqs_protocol::{BudgetMode, ErrorCode, Frame, Limits, Role, SendPolicy};
use tokio::sync::{mpsc, oneshot};

use self::heartbeat::Heartbeat;
use crate::outbound::Outbound;
use crate::quota::{IpPrefix, OpenRoom};

/// Commands queued to a room actor. Bounded so a paused actor pushes back.
const ROOM_CHANNEL: usize = 64;

#[derive(Debug, Clone, Copy)]
pub struct RoomConfig {
    /// How long one subscriber may hold back the file owner (while others keep
    /// up) before it is marked lagging. The debt decays over time.
    pub lag_timeout: Duration,
    /// How long the owner is held back for a subscriber that takes no data at
    /// all while nobody else can be sent to; then its connection is closed.
    pub stall_timeout: Duration,
    /// A room whose host approved no member within this time closes.
    pub idle_ttl: Duration,
    /// A disconnected peer keeps its seat this long, to reconnect.
    pub disconnect_grace: Duration,
    /// A member the host has not approved within this time is let go.
    pub approval_timeout: Duration,
    /// The room closes this long after it was created, whatever happens.
    pub max_lifetime: Duration,
    pub max_receivers: u32,
    /// Unapproved members rejected or kicked before the room locks itself.
    pub max_pake_failures: u32,
    /// `PAKE_MSG` / `KEY_CONFIRM` frames a member may send before approval.
    pub max_pairing_frames: u32,
    /// Distinct file owners with a file still being sent.
    pub max_concurrent_senders: u32,
    /// Registered per-person invites not used yet.
    pub max_invites: u32,
    pub files: FileLimits,
    /// Bytes the relay may send out for the room over its life.
    pub max_room_egress: u64,
    /// Control bytes its approved peers may have the relay send.
    pub max_room_control_egress: u64,
    /// Owners may upload `1 + retransmit_allowance` times each file's size times
    /// its targets.
    pub retransmit_allowance: f64,
}

/// Per-room state fixed at creation.
#[derive(Debug)]
struct RoomInit {
    /// `None` only for benchmark rooms, which accept any host.
    host_token: Option<Token>,
    settings: RoomSettings,
    /// The room closes at this instant unless a member has joined.
    idle_deadline: Option<tokio::time::Instant>,
    /// The budget mode the room was created in; its limits follow from it.
    mode: BudgetMode,
    /// Counts the room against its creator's network while it is open.
    open_room: Option<OpenRoom>,
}

/// Identifies one connection of a peer, so frames from a connection that a
/// reconnect replaced are ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConnId(u64);

/// The fields of `JOIN_ROOM` the room needs.
pub struct JoinRequest {
    /// The network the connection comes from, for per-IP quotas.
    pub client: IpPrefix,
    pub role: Role,
    pub device_name: String,
    pub host_token: Option<String>,
    /// Present when joining by a per-person invite.
    pub invite_id: Option<String>,
    /// Present when reconnecting.
    pub session_token: Option<String>,
}

pub enum RoomCmd {
    Join {
        request: JoinRequest,
        out: Outbound,
        reply: oneshot::Sender<Result<Joined, JoinError>>,
    },
    Frame {
        from: u32,
        conn: ConnId,
        frame: Frame,
        /// For a `DATA_CHUNK`: its room in the inbound budget, given back
        /// once the actor has handled it.
        held: Option<Held>,
    },
    /// Whether `session_token` still holds a seat. Changes nothing.
    CheckSeat {
        session_token: String,
        reply: oneshot::Sender<bool>,
    },
    /// The connection ended (closed by the client or lost).
    Disconnected { peer: u32, conn: ConnId },
}

/// A successful `JOIN_ROOM`.
#[derive(Clone)]
pub struct Joined {
    pub peer_id: u32,
    pub conn: ConnId,
    /// Unpadded base64url; presented again in `JOIN_ROOM` to reconnect.
    pub session_token: String,
    pub send_policy: SendPolicy,
    pub limits: Limits,
}

// The `Debug` impls below leave out tokens and device names, which must
// never reach a log line, even through a `{:?}` added later.

impl fmt::Debug for JoinRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JoinRequest")
            .field("client", &self.client)
            .field("role", &self.role)
            .field("host_token", &self.host_token.as_ref().map(|_| ".."))
            .field("invite", &self.invite_id.is_some())
            .field("session_token", &self.session_token.as_ref().map(|_| ".."))
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for RoomCmd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Join { request, .. } => f.debug_tuple("Join").field(request).finish(),
            Self::Frame {
                from, conn, frame, ..
            } => f
                .debug_struct("Frame")
                .field("from", from)
                .field("conn", conn)
                .field("msg_type", &frame.msg_type)
                .finish_non_exhaustive(),
            Self::CheckSeat { .. } => f.write_str("CheckSeat(..)"),
            Self::Disconnected { peer, conn } => f
                .debug_struct("Disconnected")
                .field("peer", peer)
                .field("conn", conn)
                .finish(),
        }
    }
}

impl fmt::Debug for Joined {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Joined")
            .field("peer_id", &self.peer_id)
            .field("conn", &self.conn)
            .field("send_policy", &self.send_policy)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum JoinError {
    #[error("missing or wrong host_token")]
    BadHostToken,
    #[error("the room already has a host")]
    HostTaken,
    #[error("unknown session_token")]
    UnknownSession,
    #[error("the room is full")]
    RoomFull,
    #[error("the room is locked")]
    RoomLocked,
    #[error("unknown, used or revoked invite, or the room needs one")]
    InviteInvalid,
    #[error("the relay cannot issue a session right now")]
    Unavailable,
}

impl JoinError {
    /// The wire code sent in `ERROR` (docs/design/07-limits-and-quota.md, error codes).
    #[must_use]
    pub fn code(self) -> ErrorCode {
        match self {
            Self::BadHostToken | Self::UnknownSession => ErrorCode::ProtocolViolation,
            Self::HostTaken | Self::RoomFull => ErrorCode::RoomFull,
            Self::RoomLocked => ErrorCode::RoomLocked,
            Self::InviteInvalid => ErrorCode::InviteInvalid,
            Self::Unavailable => ErrorCode::ServerBusy,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RoomHandle {
    commands: mpsc::Sender<RoomCmd>,
    heartbeat: Arc<Heartbeat>,
    inbound: Arc<InboundBudget>,
}

impl RoomHandle {
    pub async fn send(&self, cmd: RoomCmd) -> bool {
        self.commands.send(cmd).await.is_ok()
    }

    /// Waits until a chunk of `len` bytes fits in the room's inbound budget.
    pub async fn hold(&self, len: usize) -> Option<Held> {
        self.inbound.hold(len).await
    }
}

#[cfg(test)]
impl RoomInit {
    /// A room that accepts any host and never goes idle.
    fn open() -> Self {
        Self {
            host_token: None,
            settings: RoomSettings {
                send_policy: SendPolicy::HostAndMembers,
                shared_code: true,
            },
            idle_deadline: None,
            mode: BudgetMode::Normal,
            open_room: None,
        }
    }
}

#[cfg(test)]
impl RoomConfig {
    fn for_tests() -> Self {
        Self {
            lag_timeout: Duration::from_millis(200),
            stall_timeout: Duration::from_secs(1),
            idle_ttl: Duration::from_secs(60),
            disconnect_grace: Duration::from_secs(60),
            approval_timeout: Duration::from_secs(30),
            max_lifetime: Duration::from_secs(3 * 3600),
            max_receivers: 5,
            max_pake_failures: 3,
            max_pairing_frames: 8,
            max_concurrent_senders: 2,
            max_invites: 3,
            files: FileLimits {
                max_file_size: 1 << 30,
                max_files: 4,
                max_room_upload: 3 << 29,
                chunk_size_min: 1024,
                chunk_size_max: 1 << 20,
            },
            max_room_egress: 4 << 30,
            max_room_control_egress: 1 << 20,
            retransmit_allowance: 0.5,
        }
    }
}
