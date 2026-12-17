//! Rooms (docs/design/05-relay-server.md): the registry and one actor task per room.
//!
//! One task owns all room state. Connections send it [`RoomCmd`]s over a
//! bounded channel; when the actor pauses (a live subscriber's queue is full)
//! the channel fills and the sender's transport stops being read, which
//! pushes back on the file owner.
//!
//! Not yet enforced: PAKE approval, quota and `send_policy`.

mod actor;
mod registry;
mod token;

pub use registry::{Admission, CreateError, Registry, RegistryConfig, RoomSettings};
pub use token::Token;

use std::time::Duration;

use qqs_protocol::{ErrorCode, Frame, Role, SendPolicy};
use tokio::sync::{mpsc, oneshot};

use crate::outbound::Outbound;

/// Commands queued to a room actor. Bounded so a paused actor pushes back.
const ROOM_CHANNEL: usize = 64;

#[derive(Debug, Clone, Copy)]
pub struct RoomConfig {
    /// How long one subscriber may hold back the file owner (while others keep
    /// up) before it is marked lagging. The debt decays over time.
    pub lag_timeout: Duration,
}

/// Per-room state fixed at creation.
#[derive(Debug)]
struct RoomInit {
    /// `None` only for benchmark rooms, which accept any host.
    host_token: Option<Token>,
    settings: RoomSettings,
    /// The room closes at this instant unless a member has joined.
    idle_deadline: Option<tokio::time::Instant>,
}

#[derive(Debug)]
pub enum RoomCmd {
    Join {
        role: Role,
        device_name: String,
        host_token: Option<String>,
        out: Outbound,
        reply: oneshot::Sender<Result<Joined, JoinError>>,
    },
    Frame {
        from: u32,
        frame: Frame,
    },
    Leave {
        peer: u32,
    },
}

/// A successful `JOIN_ROOM`.
#[derive(Debug, Clone, Copy)]
pub struct Joined {
    pub peer_id: u32,
    pub send_policy: SendPolicy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum JoinError {
    #[error("missing or wrong host_token")]
    BadHostToken,
    #[error("the room already has a host")]
    HostTaken,
}

impl JoinError {
    /// The wire code sent in `ERROR` (docs/design/07-limits-and-quota.md, error codes).
    #[must_use]
    pub fn code(self) -> ErrorCode {
        match self {
            Self::BadHostToken => ErrorCode::ProtocolViolation,
            Self::HostTaken => ErrorCode::RoomFull,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RoomHandle(mpsc::Sender<RoomCmd>);

impl RoomHandle {
    pub async fn send(&self, cmd: RoomCmd) -> bool {
        self.0.send(cmd).await.is_ok()
    }
}

#[cfg(test)]
impl RoomInit {
    /// A room that accepts any host and never expires.
    fn open() -> Self {
        Self {
            host_token: None,
            settings: RoomSettings {
                send_policy: SendPolicy::HostAndMembers,
                shared_code: true,
            },
            idle_deadline: None,
        }
    }
}
