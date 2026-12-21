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
    pub max_room_lifetime: Dur,
    /// Room closes if no receiver joined within this time.
    pub idle_ttl: Dur,
    /// A disconnected peer keeps its seat this long, to resume.
    pub disconnect_grace: Dur,
    /// A member the host has not approved within this time is let go.
    pub approval_timeout: Dur,
    /// After this many failed pairings the room stops admitting new peers.
    pub max_pake_failures: u32,
    pub max_concurrent_senders: u32,
    pub max_invites: u32,
    pub default_send_policy: SendPolicy,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Capacity {
    pub max_connections: u32,
    pub max_rooms: u32,
    pub max_active_transfer_rooms: u32,
    pub per_receiver_queue: ByteSize,
    /// Total time a receiver may hold back the file owner before it is lagging.
    pub lag_timeout: Dur,
    /// How long a receiver that takes no data at all may hold back the file
    /// owner before its connection is closed.
    pub stall_timeout: Dur,
    pub global_buffer: ByteSize,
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
mod tests {
    use std::time::Duration;

    use super::*;

    const EXAMPLE: &str = include_str!("../../../../config/relay.example.toml");

    fn no_env() -> Vec<(String, String)> {
        Vec::new()
    }

    fn env(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|&(k, v)| (k.to_owned(), v.to_owned()))
            .collect()
    }

    #[test]
    fn example_config_is_valid() {
        let c = Config::from_toml(EXAMPLE, no_env()).expect("example config");
        assert_eq!(c.transport.wt_mode, WtMode::OptIn);
        assert_eq!(c.frame.chunk_size_max, ByteSize(1 << 20));
        assert_eq!(c.file.max_file_size, ByteSize(2 << 30));
        assert_eq!(c.budget.monthly_egress, ByteSize(8_000_000_000_000));
        assert_eq!(c.room.max_room_lifetime, Dur(Duration::from_secs(3 * 3600)));
        assert_eq!(c.capacity.lag_timeout, Dur(Duration::from_secs(2)));
        assert_eq!(c.capacity.stall_timeout, Dur(Duration::from_secs(30)));
        assert_eq!(c.room.approval_timeout, Dur(Duration::from_secs(120)));
        assert_eq!(c.transport.idle_timeout, Dur(Duration::from_secs(45)));
        assert_eq!(c.bandwidth.global_egress, Bitrate(400_000_000));
        assert_eq!(c.bandwidth.global_egress.bytes_per_sec(), 50_000_000);
        assert_eq!(
            c.per_ip.room_create_rate,
            Rate {
                count: 10,
                per: Duration::from_secs(3600)
            }
        );
        assert_eq!(c.room.default_send_policy, SendPolicy::HostAndMembers);
        assert_eq!(c.transport.quic.keep_alive, Dur(Duration::from_secs(10)));
    }

    #[test]
    fn env_overrides_values() {
        let c = Config::from_toml(
            EXAMPLE,
            env(&[
                ("QQS_BUDGET__MONTHLY_EGRESS", "6TB"),
                ("QQS_ROOM__MAX_RECEIVERS", "3"),
                ("QQS_BUDGET__SOFT_THRESHOLD", "0.7"),
                ("QQS_TRANSPORT__WT_MODE", "off"),
                ("QQS_TRANSPORT__QUIC__KEEP_ALIVE", "5s"),
                ("QQS_SERVER__PUBLIC_HOST", "1234"),
                (
                    "QQS_SERVER__ALLOWED_ORIGINS",
                    r#"["https://a.example", "http://localhost:5173"]"#,
                ),
                // Not overrides: no section separator, or another prefix.
                ("QQS_WS_ADDR", "garbage"),
                ("HOME", "/home/x"),
            ]),
        )
        .expect("config with overrides");
        assert_eq!(c.budget.monthly_egress, ByteSize(6_000_000_000_000));
        assert_eq!(c.room.max_receivers, 3);
        assert!((c.budget.soft_threshold - 0.7).abs() < f64::EPSILON);
        assert_eq!(c.transport.wt_mode, WtMode::Off);
        assert_eq!(c.transport.quic.keep_alive, Dur(Duration::from_secs(5)));
        assert_eq!(c.server.public_host, "1234");
        assert_eq!(c.server.allowed_origins.len(), 2);
    }

    #[test]
    fn env_unknown_key_is_rejected() {
        let err = Config::from_toml(EXAMPLE, env(&[("QQS_ROOM__MAX_RECIEVERS", "3")]))
            .expect_err("typo must fail");
        assert!(err.to_string().contains("max_recievers"), "{err}");
    }

    #[test]
    fn env_cannot_replace_section() {
        let err = Config::from_toml(EXAMPLE, env(&[("QQS_TRANSPORT__QUIC", "1")]))
            .expect_err("section replaced");
        assert!(matches!(err, ConfigError::Env { .. }), "{err}");
    }

    #[test]
    fn unknown_toml_key_is_rejected() {
        let text = format!("{EXAMPLE}\n[extra]\nfoo = 1\n");
        assert!(Config::from_toml(&text, no_env()).is_err());
    }

    #[test]
    fn validation_reports_every_problem() {
        let err = Config::from_toml(
            EXAMPLE,
            env(&[
                ("QQS_FRAME__CHUNK_SIZE_MIN", "2MiB"),
                ("QQS_ROOM__DEFAULT_SEND_POLICY", "mesh"),
                ("QQS_BUDGET__SOFT_THRESHOLD", "1.0"),
                ("QQS_BUDGET__BILLING_CYCLE_DAY", "31"),
                ("QQS_SERVER__TLS", "false"),
                ("QQS_CAPACITY__PER_RECEIVER_QUEUE", "512KiB"),
                (
                    "QQS_SERVER__ALLOWED_ORIGINS",
                    r#"["https://a.example/path"]"#,
                ),
            ]),
        )
        .expect_err("invalid config");
        let msg = err.to_string();
        for needle in [
            "chunk_size_min",
            "mesh",
            "soft_threshold",
            "billing_cycle_day",
            "server.tls",
            "per_receiver_queue",
            "allowed_origins",
        ] {
            assert!(msg.contains(needle), "missing {needle}: {msg}");
        }
    }
}
