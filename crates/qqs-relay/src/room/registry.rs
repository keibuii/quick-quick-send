//! `room_code → handle` lookup and room creation. Holds no room state; the
//! map is never locked across `.await`.

use std::sync::Arc;
use std::time::Duration;

use dashmap::DashMap;
use dashmap::mapref::entry::Entry;
use qqs_protocol::{BudgetMode, Limits, Role, SendPolicy};
use serde::Serialize;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;

use super::actor::RoomActor;
use super::token::Token;
use super::{InboundBudget, ROOM_CHANNEL, RoomCmd, RoomConfig, RoomHandle, RoomInit, SaverLimits};
use crate::quota::{OpenRoom, Quotas};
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
    /// Limits of rooms created in normal mode.
    pub room: RoomConfig,
    pub saver: SaverLimits,
    pub max_rooms: usize,
    pub admission: Admission,
    /// Bytes of `DATA_CHUNK` that may wait for one room actor.
    pub room_inbound: u32,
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

/// What became of a seat a device remembers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SeatState {
    Held,
    /// The room is open, but the seat was given up.
    Lost,
    Closed,
}

#[derive(Debug, Clone)]
pub struct Registry {
    rooms: Arc<DashMap<String, RoomHandle>>,
    config: RegistryConfig,
    stats: Arc<Stats>,
    quotas: Quotas,
}

impl Registry {
    #[must_use]
    pub fn new(config: RegistryConfig, stats: Arc<Stats>, quotas: Quotas) -> Self {
        Self {
            rooms: Arc::new(DashMap::new()),
            config,
            stats,
            quotas,
        }
    }

    /// What a room created in `mode` allows.
    #[must_use]
    pub fn limits(&self, mode: BudgetMode) -> Limits {
        self.room_config(mode).limits(mode)
    }

    fn room_config(&self, mode: BudgetMode) -> RoomConfig {
        self.config.room.in_mode(mode, &self.config.saver)
    }

    /// Open rooms. The `max_rooms` check uses it, so concurrent creations may
    /// overshoot the limit by a few rooms; that is acceptable for a soft cap.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rooms.len()
    }

    /// Creates a room under a random free code, for `POST /api/v1/rooms`,
    /// with the limits of `mode`; `open_room` is released when it closes.
    pub fn create(
        &self,
        settings: RoomSettings,
        mode: BudgetMode,
        open_room: OpenRoom,
    ) -> Result<CreatedRoom, CreateError> {
        if self.rooms.len() >= self.config.max_rooms {
            return Err(CreateError::Full);
        }
        let host_token = Token::generate()?;
        let mut init = Some(RoomInit {
            host_token: Some(host_token.clone()),
            settings,
            idle_deadline: Some(Instant::now() + self.config.room.idle_ttl),
            mode,
            open_room: Some(open_room),
        });
        for _ in 0..CODE_ATTEMPTS {
            let code = random_room_code()?;
            if let Entry::Vacant(slot) = self.rooms.entry(code.clone())
                && let Some(init) = init.take()
            {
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

    /// Rooms whose actor has been on one command for longer than `after`.
    #[must_use]
    pub fn stuck_rooms(&self, after: Duration) -> usize {
        let now = Instant::now();
        self.rooms
            .iter()
            .filter(|room| {
                room.heartbeat
                    .busy_for(now)
                    .is_some_and(|busy| busy > after)
            })
            .count()
    }

    /// What became of the seat in room `code` that `session_token` was issued for.
    pub async fn seat(&self, code: &str, session_token: String) -> SeatState {
        // Cloned out, so the map is not locked while waiting for the room.
        let Some(room) = self.rooms.get(code).map(|r| r.clone()) else {
            return SeatState::Closed;
        };
        let (reply, answer) = oneshot::channel();
        let cmd = RoomCmd::CheckSeat {
            session_token,
            reply,
        };
        if !room.send(cmd).await {
            return SeatState::Closed;
        }
        match answer.await {
            Ok(true) => SeatState::Held,
            Ok(false) => SeatState::Lost,
            Err(_) => SeatState::Closed,
        }
    }

    fn open_for_benchmark(&self, code: &str) -> RoomHandle {
        let init = RoomInit {
            host_token: None,
            settings: RoomSettings {
                send_policy: SendPolicy::HostAndMembers,
                shared_code: true,
            },
            idle_deadline: None,
            mode: BudgetMode::Normal,
            open_room: None,
        };
        self.rooms
            .entry(code.to_owned())
            .or_insert_with(|| self.spawn(code.to_owned(), init))
            .clone()
    }

    /// Starts the actor; it removes its own entry when the room closes.
    fn spawn(&self, code: String, init: RoomInit) -> RoomHandle {
        let (tx, rx) = mpsc::channel(ROOM_CHANNEL);
        let config = self.room_config(init.mode);
        let (stats, quotas) = (self.stats.clone(), self.quotas.clone());
        let actor = RoomActor::new(code.clone(), config, stats, quotas, init);
        let heartbeat = actor.heartbeat();
        let inbound = InboundBudget::new(self.config.room_inbound, self.quotas.transfers.gauge());
        let rooms = self.rooms.clone();
        // A panic skips the removal, so the room stays listed as stuck.
        tokio::spawn(async move {
            actor.run(rx).await;
            rooms.remove(&code);
        });
        RoomHandle {
            commands: tx,
            heartbeat,
            inbound: Arc::new(inbound),
        }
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
    use std::net::IpAddr;
    use std::time::Duration;

    use super::*;
    use crate::quota::{IpLimits, IpPrefix, QuotaManager};

    fn registry(max_rooms: usize, admission: Admission) -> Registry {
        Registry::new(
            RegistryConfig {
                room: RoomConfig::for_tests(),
                saver: SaverLimits {
                    max_file_size: 1,
                    max_receivers: 1,
                    max_room_upload: 1,
                },
                max_rooms,
                admission,
                room_inbound: 1 << 20,
            },
            Arc::new(Stats::default()),
            Quotas::unlimited(),
        )
    }

    fn open_room(quota: &Arc<QuotaManager>) -> OpenRoom {
        let client = IpPrefix::from(IpAddr::from([203, 0, 113, 1]));
        quota
            .open_room(client, std::time::Instant::now())
            .expect("open room")
    }

    fn create(reg: &Registry) -> Result<CreatedRoom, CreateError> {
        let quota = Quotas::unlimited().per_ip;
        reg.create(SETTINGS, BudgetMode::Normal, open_room(&quota))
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
        let a = create(&reg).expect("first room");
        let b = create(&reg).expect("second room");
        assert_ne!(a.code, b.code);
        assert!(reg.find(&a.code, Role::Member).is_some());
        assert!(matches!(create(&reg), Err(CreateError::Full)));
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
        let quota = Arc::new(QuotaManager::new(IpLimits {
            max_open_rooms: 1,
            ..IpLimits::unlimited()
        }));
        let room = reg
            .create(SETTINGS, BudgetMode::Normal, open_room(&quota))
            .expect("room");
        tokio::time::sleep(Duration::from_secs(61)).await;
        tokio::task::yield_now().await;
        assert!(reg.find(&room.code, Role::Member).is_none());
        let _again = open_room(&quota);
    }

    #[test]
    fn saver_rooms_get_saver_limits() {
        let reg = registry(10, Admission::Created);
        assert_eq!(reg.limits(BudgetMode::Saver).max_receivers, 1);
        assert_eq!(reg.limits(BudgetMode::Normal).max_receivers, 5);
    }

    #[tokio::test]
    async fn an_idle_room_is_not_stuck() {
        let reg = registry(4, Admission::Created);
        create(&reg).expect("room");
        assert_eq!(reg.len(), 1);
        assert_eq!(reg.stuck_rooms(Duration::ZERO), 0);
    }
}
