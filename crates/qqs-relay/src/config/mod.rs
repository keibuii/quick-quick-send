//! `relay.toml`: typed config, environment overrides and validation.
//!
//! Every limit the relay enforces comes from here (docs/design/07-limits-and-quota.md).
//! Values are read from a TOML file, then overridden by `QQS_<SECTION>__<KEY>`
//! environment variables (nested sections: `QQS_TRANSPORT__QUIC__KEEP_ALIVE`),
//! then validated as a whole. Unknown keys are errors, so a typo never falls
//! back to a default silently.

mod env;
mod layers;
mod units;
mod validate;

use std::net::SocketAddr;
use std::path::PathBuf;

use qqs_protocol::SendPolicy;
use serde::{Deserialize, Serialize};

pub use units::{Bitrate, ByteSize, Dur, IpNet, Rate};

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot read {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("invalid TOML in {path}: {source}")]
    Syntax {
        path: PathBuf,
        source: toml::de::Error,
    },
    #[error("invalid TOML: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("environment override {var}: {reason}")]
    Env { var: String, reason: String },
    #[error("invalid config: {0}")]
    Invalid(String),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub server: Server,
    pub transport: Transport,
    pub runtime: Runtime,
    pub frame: Frame,
    pub file: File,
    pub room: Room,
    pub capacity: Capacity,
    pub bandwidth: Bandwidth,
    pub budget: Budget,
    pub per_ip: PerIp,
    pub monitoring: Monitoring,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Server {
    pub public_host: String,
    /// TCP: HTTPS + WebSocket.
    pub ws_listen: SocketAddr,
    /// UDP: HTTP/3 + WebTransport.
    pub wt_listen: SocketAddr,
    /// Off when a reverse proxy does HTTPS on port 443; `tls_cert` and
    /// `tls_key` are then unused.
    pub tls: bool,
    /// Proxies whose `X-Forwarded-For` is believed.
    pub trusted_proxies: Vec<IpNet>,
    pub tls_cert: PathBuf,
    pub tls_key: PathBuf,
    /// Where `budget.json` is persisted.
    pub state_dir: PathBuf,
    /// `Origin` values accepted for REST, WS and WT.
    pub allowed_origins: Vec<String>,
    /// Networks allowed to read `/metrics`.
    pub metrics_allow: Vec<IpNet>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transport {
    pub wt_mode: WtMode,
    /// A connection that sends no frame for this long is closed; clients
    /// `PING` every 15 s.
    pub idle_timeout: Dur,
    pub quic: Quic,
}

/// When clients may use WebTransport (ADR-0009).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WtMode {
    Off,
    OptIn,
    Auto,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Quic {
    #[expect(
        dead_code,
        reason = "applied when the WebTransport listener is tuned (Phase 3)"
    )]
    pub receive_window: ByteSize,
    #[expect(
        dead_code,
        reason = "applied when the WebTransport listener is tuned (Phase 3)"
    )]
    pub send_window: ByteSize,
    pub max_idle_timeout: Dur,
    pub keep_alive: Dur,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Runtime {
    pub worker_threads: usize,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub chunk_size_min: ByteSize,
    pub chunk_size_max: ByteSize,
    pub control_frame_max: ByteSize,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    pub max_file_size: ByteSize,
    pub max_files_per_room: u32,
    /// Sum of all files announced in one room.
    pub max_room_upload: ByteSize,
    /// Owners may upload at most `(1 + retransmit_allowance) ×` each file's size
    /// times its targets.
    pub retransmit_allowance: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Room {
    pub max_receivers: u32,
    pub max_room_egress: ByteSize,
    /// Control frames, not counted in `max_room_egress`; past it the room
    /// closes. Optional, so a `relay.toml` from before it still loads.
    #[serde(default = "default_room_control_egress")]
    pub max_room_control_egress: ByteSize,
    pub max_room_lifetime: Dur,
    /// Room closes if the host approved no member within this time.
    pub idle_ttl: Dur,
    /// A disconnected peer keeps its seat this long, to resume.
    pub disconnect_grace: Dur,
    /// A member the host has not approved within this time is let go.
    pub approval_timeout: Dur,
    /// After this many failed pairings the room stops admitting new peers.
    pub max_pake_failures: u32,
    /// `PAKE_MSG` / `KEY_CONFIRM` frames a member may send before approval;
    /// past that its connection is closed.
    pub max_pairing_frames: u32,
    pub max_concurrent_senders: u32,
    pub max_invites: u32,
    pub default_send_policy: SendPolicy,
}

fn default_room_control_egress() -> ByteSize {
    ByteSize(64 << 20)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Capacity {
    pub max_connections: u32,
    pub max_rooms: u32,
    pub max_active_transfer_rooms: u32,
    pub per_receiver_queue: ByteSize,
    /// `DATA_CHUNK` bytes that may wait for one room actor, e.g. while egress
    /// pacing holds the owner back; counted in `global_buffer`.
    pub per_room_inbound: ByteSize,
    /// Total time a receiver may hold back the file owner before it is lagging.
    pub lag_timeout: Dur,
    /// How long a receiver that takes no data at all may hold back the file
    /// owner before its connection is closed.
    pub stall_timeout: Dur,
    pub global_buffer: ByteSize,
    /// `JOIN_ROOM`s naming no open room, from all clients together; past it
    /// every room lookup waits (room codes have only 4 digits).
    pub failed_lookup_rate: Rate,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bandwidth {
    pub global_egress: Bitrate,
    pub room_egress_max: Bitrate,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    pub monthly_egress: ByteSize,
    pub daily_egress: ByteSize,
    /// Fraction of the daily or monthly budget that switches to saver mode.
    pub soft_threshold: f64,
    /// Fraction that pauses new rooms.
    pub hard_threshold: f64,
    pub billing_cycle_day: u8,
    /// IANA name; the daily budget resets at local midnight.
    pub timezone: String,
    pub persist_interval: Dur,
    /// Limits for rooms created in saver mode.
    pub saver_max_file_size: ByteSize,
    pub saver_max_receivers: u32,
    pub saver_max_room_upload: ByteSize,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PerIp {
    pub max_open_rooms: u32,
    /// Open WS and WT connections from one network.
    pub max_connections: u32,
    pub daily_upload: ByteSize,
    pub daily_egress: ByteSize,
    pub room_create_rate: Rate,
    pub join_rate: Rate,
    /// The `/56` and `/48` around an IPv6 network may use this many times a
    /// network's limits together.
    pub ipv6_56_factor: u32,
    pub ipv6_48_factor: u32,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Monitoring {
    /// healthchecks.io-style ping URL; empty: no pings. Anyone holding it can
    /// fake the relay's health, so it is never printed.
    pub healthcheck_url: String,
    pub healthcheck_interval: Dur,
    /// A room actor on one command for longer than this is stuck.
    pub stuck_after: Dur,
}

impl std::fmt::Debug for Monitoring {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Monitoring")
            .field("healthcheck_url", &"<redacted>")
            .field("healthcheck_interval", &self.healthcheck_interval)
            .field("stuck_after", &self.stuck_after)
            .finish()
    }
}

impl Config {
    /// Reads `paths`, later files overriding earlier ones, applies `QQS_*`
    /// overrides from `env` and validates.
    pub fn load(
        paths: &[PathBuf],
        env: impl IntoIterator<Item = (String, String)>,
    ) -> Result<Self, ConfigError> {
        let mut table = toml::Table::new();
        for path in paths {
            layers::merge(&mut table, layers::read(path)?);
        }
        Self::from_table(table, env)
    }

    fn from_table(
        mut table: toml::Table,
        env: impl IntoIterator<Item = (String, String)>,
    ) -> Result<Self, ConfigError> {
        env::apply(&mut table, env)?;
        let config = Self::deserialize(table)?;
        config.validate()?;
        Ok(config)
    }

    #[cfg(test)]
    pub fn from_toml(
        text: &str,
        env: impl IntoIterator<Item = (String, String)>,
    ) -> Result<Self, ConfigError> {
        Self::from_table(text.parse()?, env)
    }
}

#[cfg(test)]
mod tests;
