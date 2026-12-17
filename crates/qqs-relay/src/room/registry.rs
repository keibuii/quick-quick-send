//! `room_code → handle` lookup and room creation. Holds no room state; the
//! map is never locked across `.await`.

use std::sync::Arc;
use std::time::Duration;

use dashmap::DashMap;
use dashmap::mapref::entry::Entry;
use qqs_protocol::{Role, SendPolicy};
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::actor::RoomActor;
use super::token::Token;
use super::{ROOM_CHANNEL, RoomConfig, RoomHandle, RoomInit};
use crate::stats::Stats;

/// Room codes are 4 decimal digits (docs/design/02-room-model.md §2).
pub const ROOM_CODE_SPACE: u32 = 10_000;
/// Random codes tried before giving up on finding a free one.
const CODE_ATTEMPTS: usize = 64;

/// How rooms come into existence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    /// Only `POST /api/v1/rooms` creates rooms; the host must present its `host_token`.
    Created,
    /// Benchmark only: the host's `JOIN_ROOM` opens a room under any code, no token.
    OpenOnHostJoin,
}

#[derive(Debug, Clone, Copy)]
pub struct RegistryConfig {
    pub room: RoomConfig,
    pub max_rooms: usize,
    /// A room nobody joined as a member within this time closes.
    pub idle_ttl: Duration,
    pub admission: Admission,
}

/// What the host chose when creating the room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoomSettings {
    pub send_policy: SendPolicy,
    /// `false`: only peers holding a per-person invite may join (ADR-0008).
    pub shared_code: bool,
}

#[derive(Debug)]
pub struct CreatedRoom {
    pub code: String,
    pub host_token: Token,
}

#[derive(Debug, thiserror::Error)]
pub enum CreateError {
    #[error("room limit reached")]
    Full,
    #[error("OS random source failed: {0}")]
    Random(#[from] getrandom::Error),
}

#[derive(Debug, Clone)]
pub struct Registry {
    rooms: Arc<DashMap<String, RoomHandle>>,
    config: RegistryConfig,
    stats: Arc<Stats>,
}

impl Registry {
    #[must_use]
    pub fn new(config: RegistryConfig, stats: Arc<Stats>) -> Self {
        Self {
            rooms: Arc::new(DashMap::new()),
            config,
            stats,
        }
    }

    /// Open rooms. The `max_rooms` check uses it, so concurrent creations may
    /// overshoot the limit by a few rooms; that is acceptable for a soft cap.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rooms.len()
    }

    /// Creates a room under a random free code, for `POST /api/v1/rooms`.
    pub fn create(&self, settings: RoomSettings) -> Result<CreatedRoom, CreateError> {
        if self.rooms.len() >= self.config.max_rooms {
            return Err(CreateError::Full);
        }
        let host_token = Token::generate()?;
        for _ in 0..CODE_ATTEMPTS {
            let code = random_room_code()?;
            if let Entry::Vacant(slot) = self.rooms.entry(code.clone()) {
                let init = RoomInit {
                    host_token: Some(host_token.clone()),
                    settings,
                    idle_deadline: Some(Instant::now() + self.config.idle_ttl),
                };
                slot.insert(self.spawn(code.clone(), init));
                return Ok(CreatedRoom { code, host_token });
            }
        }
        Err(CreateError::Full)
    }

    /// The room a `JOIN_ROOM` refers to, if it exists.
    #[must_use]
    pub fn find(&self, code: &str, role: Role) -> Option<RoomHandle> {
        if let Some(handle) = self.rooms.get(code) {
            return Some(handle.clone());
        }
        let opens = self.config.admission == Admission::OpenOnHostJoin && role == Role::Host;
        opens.then(|| self.open_for_benchmark(code))
    }

    fn open_for_benchmark(&self, code: &str) -> RoomHandle {
        let init = RoomInit {
            host_token: None,
            settings: RoomSettings {
                send_policy: SendPolicy::HostAndMembers,
                shared_code: true,
            },
            idle_deadline: None,
        };
        self.rooms
            .entry(code.to_owned())
            .or_insert_with(|| self.spawn(code.to_owned(), init))
            .clone()
    }

    /// Starts the actor; it removes its own entry when the room closes.
    fn spawn(&self, code: String, init: RoomInit) -> RoomHandle {
        let (tx, rx) = mpsc::channel(ROOM_CHANNEL);
        let actor = RoomActor::new(code.clone(), self.config.room, self.stats.clone(), init);
        let rooms = self.rooms.clone();
        tokio::spawn(async move {
            actor.run(rx).await;
            rooms.remove(&code);
        });
        RoomHandle(tx)
    }
}

/// A uniformly random 4-digit code (`"0042"`).
fn random_room_code() -> Result<String, getrandom::Error> {
    // Rejection sampling: drop the top partial range so every code is equally likely.
    const ACCEPT_BELOW: u32 = u32::MAX - u32::MAX % ROOM_CODE_SPACE;
    loop {
        let mut bytes = [0; 4];
        getrandom::fill(&mut bytes)?;
        let n = u32::from_le_bytes(bytes);
        if n < ACCEPT_BELOW {
            return Ok(format!("{:04}", n % ROOM_CODE_SPACE));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry(max_rooms: usize, admission: Admission) -> Registry {
        Registry::new(
            RegistryConfig {
                room: RoomConfig {
                    lag_timeout: Duration::from_secs(2),
                },
                max_rooms,
                idle_ttl: Duration::from_secs(60),
                admission,
            },
            Arc::new(Stats::default()),
        )
    }

    const SETTINGS: RoomSettings = RoomSettings {
        send_policy: SendPolicy::HostAndMembers,
        shared_code: true,
    };

    #[test]
    fn room_codes_are_four_digits() {
        for _ in 0..200 {
            let code = random_room_code().expect("random");
            assert_eq!(code.len(), 4);
            assert!(code.bytes().all(|b| b.is_ascii_digit()), "{code}");
        }
    }

    #[tokio::test]
    async fn created_rooms_are_findable_and_capped() {
        let reg = registry(2, Admission::Created);
        let a = reg.create(SETTINGS).expect("first room");
        let b = reg.create(SETTINGS).expect("second room");
        assert_ne!(a.code, b.code);
        assert!(reg.find(&a.code, Role::Member).is_some());
        assert!(matches!(reg.create(SETTINGS), Err(CreateError::Full)));
    }

    #[tokio::test]
    async fn only_benchmark_admission_opens_rooms_on_join() {
        let created = registry(10, Admission::Created);
        assert!(created.find("1234", Role::Host).is_none());

        let open = registry(10, Admission::OpenOnHostJoin);
        assert!(open.find("1234", Role::Member).is_none());
        assert!(open.find("1234", Role::Host).is_some());
        assert!(open.find("1234", Role::Member).is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn unjoined_room_expires_after_idle_ttl() {
        let reg = registry(10, Admission::Created);
        let room = reg.create(SETTINGS).expect("room");
        tokio::time::sleep(Duration::from_secs(61)).await;
        tokio::task::yield_now().await;
        assert!(reg.find(&room.code, Role::Member).is_none());
    }
}
