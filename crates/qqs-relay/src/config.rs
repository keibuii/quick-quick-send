//! `relay.toml`: typed config, environment overrides and validation.
//!
//! Every limit the relay enforces comes from here (docs/design/07-limits-and-quota.md).
//! Values are read from a TOML file, then overridden by `QQS_<SECTION>__<KEY>`
//! environment variables (nested sections: `QQS_TRANSPORT__QUIC__KEEP_ALIVE`),
//! then validated as a whole. Unknown keys are errors, so a typo never falls
//! back to a default silently.

use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;

use qqs_protocol::SendPolicy;
use serde::Deserialize;

/// Prefix of environment overrides.
const ENV_PREFIX: &str = "QQS_";
/// Separator between sections and the key in an override name.
const ENV_SEPARATOR: &str = "__";

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot read {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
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
    pub quic: Quic,
}

/// When clients may use WebTransport (ADR-0009).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WtMode {
    Off,
    OptIn,
    Auto,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Quic {
    pub receive_window: ByteSize,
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
    /// The owner may upload at most `(1 + retransmit_allowance) ×` what it announced.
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
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PerIp {
    pub max_open_rooms: u32,
    pub daily_upload: ByteSize,
    pub daily_egress: ByteSize,
    pub room_create_rate: Rate,
    pub join_rate: Rate,
}

impl Config {
    /// Reads `path`, applies `QQS_*` overrides from `env` and validates.
    pub fn load(
        path: &Path,
        env: impl IntoIterator<Item = (String, String)>,
    ) -> Result<Self, ConfigError> {
        let text = std::fs::read_to_string(path).map_err(|source| ConfigError::Read {
            path: path.to_owned(),
            source,
        })?;
        Self::from_toml(&text, env)
    }

    /// Parses TOML text, applies `QQS_*` overrides from `env` and validates.
    pub fn from_toml(
        text: &str,
        env: impl IntoIterator<Item = (String, String)>,
    ) -> Result<Self, ConfigError> {
        let mut table: toml::Table = text.parse()?;
        apply_env(&mut table, env)?;
        let config = Self::deserialize(table)?;
        config.validate()?;
        Ok(config)
    }

    /// Cross-field checks that types alone cannot express.
    pub fn validate(&self) -> Result<(), ConfigError> {
        let mut errs = Vec::new();
        let mut check = |ok: bool, msg: &str| {
            if !ok {
                errs.push(msg.to_owned());
            }
        };
        let f = &self.frame;
        check(
            f.chunk_size_min.0 > 0 && f.chunk_size_min <= f.chunk_size_max,
            "frame.chunk_size_min must be > 0 and <= frame.chunk_size_max",
        );
        check(
            u32::try_from(f.chunk_size_max.0).is_ok(),
            "frame.chunk_size_max must fit the u32 frame length",
        );
        check(
            f.control_frame_max.0 > 0 && f.control_frame_max <= f.chunk_size_max,
            "frame.control_frame_max must be > 0 and <= frame.chunk_size_max",
        );

        let file = &self.file;
        check(file.max_file_size.0 > 0, "file.max_file_size must be > 0");
        check(
            file.max_file_size <= file.max_room_upload,
            "file.max_file_size must be <= file.max_room_upload",
        );
        check(
            file.max_files_per_room > 0,
            "file.max_files_per_room must be > 0",
        );
        check(
            (0.0..=10.0).contains(&file.retransmit_allowance),
            "file.retransmit_allowance must be in [0, 10]",
        );

        let room = &self.room;
        check(room.max_receivers > 0, "room.max_receivers must be > 0");
        check(
            room.max_concurrent_senders > 0,
            "room.max_concurrent_senders must be > 0",
        );
        check(
            room.default_send_policy != SendPolicy::Mesh,
            "room.default_send_policy = \"mesh\" is not supported yet (ADR-0007)",
        );
        for (name, d) in [
            ("room.max_room_lifetime", room.max_room_lifetime),
            ("room.idle_ttl", room.idle_ttl),
            ("room.disconnect_grace", room.disconnect_grace),
            ("capacity.lag_timeout", self.capacity.lag_timeout),
            ("budget.persist_interval", self.budget.persist_interval),
            (
                "transport.quic.max_idle_timeout",
                self.transport.quic.max_idle_timeout,
            ),
            ("transport.quic.keep_alive", self.transport.quic.keep_alive),
        ] {
            check(!d.0.is_zero(), &format!("{name} must be > 0"));
        }
        check(
            room.idle_ttl <= room.max_room_lifetime,
            "room.idle_ttl must be <= room.max_room_lifetime",
        );
        check(
            self.transport.quic.keep_alive < self.transport.quic.max_idle_timeout,
            "transport.quic.keep_alive must be < transport.quic.max_idle_timeout",
        );

        let cap = &self.capacity;
        check(
            cap.max_connections > 0,
            "capacity.max_connections must be > 0",
        );
        check(cap.max_rooms > 0, "capacity.max_rooms must be > 0");
        check(
            cap.max_active_transfer_rooms > 0 && cap.max_active_transfer_rooms <= cap.max_rooms,
            "capacity.max_active_transfer_rooms must be in [1, capacity.max_rooms]",
        );
        check(
            cap.per_receiver_queue >= f.chunk_size_max,
            "capacity.per_receiver_queue must hold at least one frame.chunk_size_max",
        );
        check(
            cap.global_buffer >= cap.per_receiver_queue,
            "capacity.global_buffer must be >= capacity.per_receiver_queue",
        );
        check(
            usize::try_from(cap.global_buffer.0).is_ok(),
            "capacity.global_buffer does not fit in memory on this platform",
        );

        let bw = &self.bandwidth;
        check(
            bw.global_egress.0 > 0,
            "bandwidth.global_egress must be > 0",
        );
        check(
            bw.room_egress_max.0 > 0 && bw.room_egress_max <= bw.global_egress,
            "bandwidth.room_egress_max must be in (0, bandwidth.global_egress]",
        );

        let b = &self.budget;
        check(
            b.daily_egress.0 > 0 && b.daily_egress <= b.monthly_egress,
            "budget.daily_egress must be in (0, budget.monthly_egress]",
        );
        check(
            0.0 < b.soft_threshold && b.soft_threshold < b.hard_threshold,
            "budget thresholds must satisfy 0 < soft_threshold < hard_threshold",
        );
        check(
            b.hard_threshold <= 1.0,
            "budget.hard_threshold must be <= 1.0",
        );
        check(
            (1..=28).contains(&b.billing_cycle_day),
            "budget.billing_cycle_day must be in [1, 28] so every month has it",
        );
        check(!b.timezone.is_empty(), "budget.timezone must not be empty");

        let ip = &self.per_ip;
        check(ip.max_open_rooms > 0, "per_ip.max_open_rooms must be > 0");
        check(ip.daily_upload.0 > 0, "per_ip.daily_upload must be > 0");
        check(ip.daily_egress.0 > 0, "per_ip.daily_egress must be > 0");

        let s = &self.server;
        check(
            !s.public_host.is_empty(),
            "server.public_host must not be empty",
        );
        check(
            !s.allowed_origins.is_empty(),
            "server.allowed_origins must not be empty",
        );
        for origin in &s.allowed_origins {
            check(
                is_origin(origin),
                &format!("server.allowed_origins: {origin:?} is not a scheme://host[:port] origin"),
            );
        }
        check(
            self.runtime.worker_threads > 0,
            "runtime.worker_threads must be > 0",
        );

        if errs.is_empty() {
            Ok(())
        } else {
            Err(ConfigError::Invalid(errs.join("; ")))
        }
    }
}

/// `https://host[:port]` (or `http://` for local development), no path.
fn is_origin(s: &str) -> bool {
    let rest = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"));
    rest.is_some_and(|r| !r.is_empty() && !r.contains('/'))
}

/// Applies `QQS_<SECTION>__<KEY>=value` overrides. Variables without the
/// separator (such as the benchmark's `QQS_WS_ADDR`) are not overrides.
///
/// The value is parsed as a TOML value (`5`, `0.9`, `true`, `["a"]`), or kept
/// as a string if it does not parse or the key already holds a string, so
/// `QQS_BUDGET__MONTHLY_EGRESS=6TB` works without quoting.
fn apply_env(
    table: &mut toml::Table,
    env: impl IntoIterator<Item = (String, String)>,
) -> Result<(), ConfigError> {
    for (var, raw) in env {
        let Some(name) = var.strip_prefix(ENV_PREFIX) else {
            continue;
        };
        if !name.contains(ENV_SEPARATOR) {
            continue;
        }
        let err = |reason: &str| ConfigError::Env {
            var: var.clone(),
            reason: reason.to_owned(),
        };
        let path: Vec<String> = name.split(ENV_SEPARATOR).map(str::to_lowercase).collect();
        if path.iter().any(String::is_empty) {
            return Err(err("empty section or key"));
        }
        let Some((key, sections)) = path.split_last() else {
            return Err(err("empty name"));
        };
        let mut node = &mut *table;
        for section in sections {
            node = node
                .entry(section.clone())
                .or_insert_with(|| toml::Value::Table(toml::Table::new()))
                .as_table_mut()
                .ok_or_else(|| err(&format!("{section} is not a section")))?;
        }
        let value = match node.get(key) {
            Some(toml::Value::String(_)) => toml::Value::String(raw),
            Some(toml::Value::Table(_)) => return Err(err("cannot replace a whole section")),
            _ => parse_env_value(&raw),
        };
        node.insert(key.clone(), value);
    }
    Ok(())
}

fn parse_env_value(raw: &str) -> toml::Value {
    format!("v = {raw}")
        .parse::<toml::Table>()
        .ok()
        .and_then(|mut t| t.remove("v"))
        .unwrap_or_else(|| toml::Value::String(raw.to_owned()))
}

/// Accepts either a TOML integer or a string with a unit.
#[derive(Deserialize)]
#[serde(untagged)]
enum IntOrStr {
    Int(u64),
    Str(String),
}

/// A size in bytes: `"2GiB"`, `"8TB"`, `"256KiB"` or a plain integer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "IntOrStr")]
pub struct ByteSize(pub u64);

impl FromStr for ByteSize {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        const UNITS: &[(&str, u64)] = &[
            ("TiB", 1 << 40),
            ("GiB", 1 << 30),
            ("MiB", 1 << 20),
            ("KiB", 1 << 10),
            ("TB", 1_000_000_000_000),
            ("GB", 1_000_000_000),
            ("MB", 1_000_000),
            ("KB", 1_000),
            ("B", 1),
        ];
        let (n, mult) = split_unit(s, UNITS).ok_or_else(|| format!("invalid size {s:?}"))?;
        n.checked_mul(mult)
            .map(Self)
            .ok_or_else(|| format!("size {s:?} overflows"))
    }
}

impl TryFrom<IntOrStr> for ByteSize {
    type Error = String;
    fn try_from(v: IntOrStr) -> Result<Self, String> {
        match v {
            IntOrStr::Int(n) => Ok(Self(n)),
            IntOrStr::Str(s) => s.parse(),
        }
    }
}

/// A duration: `"500ms"`, `"2s"`, `"15m"`, `"3h"`, `"1d"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "String")]
pub struct Dur(pub Duration);

impl FromStr for Dur {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        const UNITS: &[(&str, u64)] = &[
            ("ms", 1),
            ("s", 1_000),
            ("m", 60_000),
            ("h", 3_600_000),
            ("d", 86_400_000),
        ];
        let (n, mult) = split_unit(s, UNITS).ok_or_else(|| format!("invalid duration {s:?}"))?;
        n.checked_mul(mult)
            .map(|ms| Self(Duration::from_millis(ms)))
            .ok_or_else(|| format!("duration {s:?} overflows"))
    }
}

impl TryFrom<String> for Dur {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        s.parse()
    }
}

/// A bandwidth in bits per second: `"400Mbit/s"`, `"1Gbit/s"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "String")]
pub struct Bitrate(pub u64);

impl Bitrate {
    #[must_use]
    pub fn bytes_per_sec(self) -> u64 {
        self.0 / 8
    }
}

impl FromStr for Bitrate {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        const UNITS: &[(&str, u64)] = &[
            ("Gbit/s", 1_000_000_000),
            ("Mbit/s", 1_000_000),
            ("Kbit/s", 1_000),
            ("bit/s", 1),
        ];
        let (n, mult) = split_unit(s, UNITS).ok_or_else(|| format!("invalid bitrate {s:?}"))?;
        n.checked_mul(mult)
            .map(Self)
            .ok_or_else(|| format!("bitrate {s:?} overflows"))
    }
}

impl TryFrom<String> for Bitrate {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        s.parse()
    }
}

/// `count` events per `per`: `"10/hour"`, `"30/min"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Rate {
    pub count: u32,
    pub per: Duration,
}

impl FromStr for Rate {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let bad = || format!("invalid rate {s:?} (expected e.g. \"10/hour\")");
        let (count, unit) = s.split_once('/').ok_or_else(bad)?;
        let count: u32 = count.trim().parse().map_err(|_| bad())?;
        let per = match unit.trim() {
            "s" | "sec" | "second" => Duration::from_secs(1),
            "min" | "minute" => Duration::from_secs(60),
            "h" | "hour" => Duration::from_secs(3600),
            "d" | "day" => Duration::from_secs(86_400),
            _ => return Err(bad()),
        };
        if count == 0 {
            return Err(format!("rate {s:?} must allow at least 1 event"));
        }
        Ok(Self { count, per })
    }
}

impl TryFrom<String> for Rate {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        s.parse()
    }
}

/// An IP network in CIDR notation: `"10.0.0.0/16"`, `"::1/128"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct IpNet {
    addr: IpAddr,
    prefix: u8,
}

impl IpNet {
    #[must_use]
    pub fn contains(&self, ip: IpAddr) -> bool {
        let ip = match ip {
            IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
            IpAddr::V4(_) => ip,
        };
        match (self.addr, ip) {
            (IpAddr::V4(net), IpAddr::V4(ip)) => prefix_eq(
                u128::from(net.to_bits()),
                u128::from(ip.to_bits()),
                32,
                self.prefix,
            ),
            (IpAddr::V6(net), IpAddr::V6(ip)) => {
                prefix_eq(net.to_bits(), ip.to_bits(), 128, self.prefix)
            }
            _ => false,
        }
    }
}

fn prefix_eq(a: u128, b: u128, bits: u8, prefix: u8) -> bool {
    let shift = bits - prefix;
    shift >= bits || (a >> shift) == (b >> shift)
}

impl FromStr for IpNet {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let bad = || format!("invalid network {s:?} (expected CIDR, e.g. \"10.0.0.0/16\")");
        let (addr, prefix) = s.split_once('/').ok_or_else(bad)?;
        let addr: IpAddr = addr.parse().map_err(|_| bad())?;
        let prefix: u8 = prefix.parse().map_err(|_| bad())?;
        let max = if addr.is_ipv4() { 32 } else { 128 };
        if prefix > max {
            return Err(bad());
        }
        Ok(Self { addr, prefix })
    }
}

impl TryFrom<String> for IpNet {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        s.parse()
    }
}

impl fmt::Display for IpNet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.addr, self.prefix)
    }
}

/// Splits `"<integer><unit>"` (whitespace allowed between) and returns the
/// integer and the unit's multiplier. Units are matched in order, so longer
/// suffixes must come first.
fn split_unit(s: &str, units: &[(&str, u64)]) -> Option<(u64, u64)> {
    let s = s.trim();
    units.iter().find_map(|&(unit, mult)| {
        let n = s.strip_suffix(unit)?.trim_end();
        if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        Some((n.parse().ok()?, mult))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = include_str!("../../../config/relay.example.toml");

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
            "per_receiver_queue",
            "allowed_origins",
        ] {
            assert!(msg.contains(needle), "missing {needle}: {msg}");
        }
    }

    #[test]
    fn byte_sizes() {
        assert_eq!("256KiB".parse(), Ok(ByteSize(256 * 1024)));
        assert_eq!("1 MiB".parse(), Ok(ByteSize(1 << 20)));
        assert_eq!("400GiB".parse(), Ok(ByteSize(400 << 30)));
        assert_eq!("8TB".parse(), Ok(ByteSize(8_000_000_000_000)));
        assert_eq!("12B".parse(), Ok(ByteSize(12)));
        for bad in ["", "GiB", "1.5GiB", "-1MiB", "10 parsecs", "99999999999TiB"] {
            assert!(bad.parse::<ByteSize>().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn durations() {
        assert_eq!("500ms".parse(), Ok(Dur(Duration::from_millis(500))));
        assert_eq!("15m".parse(), Ok(Dur(Duration::from_secs(900))));
        assert_eq!("3h".parse(), Ok(Dur(Duration::from_secs(10_800))));
        for bad in ["", "5", "1.5s", "2w"] {
            assert!(bad.parse::<Dur>().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn bitrates_and_rates() {
        assert_eq!("200Mbit/s".parse(), Ok(Bitrate(200_000_000)));
        assert!("200MB/s".parse::<Bitrate>().is_err());
        assert_eq!(
            "30/min".parse(),
            Ok(Rate {
                count: 30,
                per: Duration::from_secs(60)
            })
        );
        assert!("0/min".parse::<Rate>().is_err());
        assert!("30/fortnight".parse::<Rate>().is_err());
    }

    #[test]
    fn ip_networks() {
        let net: IpNet = "10.0.0.0/16".parse().expect("v4 net");
        assert!(net.contains("10.0.255.1".parse().expect("ip")));
        assert!(!net.contains("10.1.0.1".parse().expect("ip")));
        assert!(net.contains("::ffff:10.0.1.2".parse().expect("mapped ip")));
        let all: IpNet = "0.0.0.0/0".parse().expect("any");
        assert!(all.contains("8.8.8.8".parse().expect("ip")));
        let v6: IpNet = "2001:db8::/32".parse().expect("v6 net");
        assert!(v6.contains("2001:db8:1::5".parse().expect("ip")));
        assert!(!v6.contains("10.0.0.1".parse().expect("ip")));
        assert!("10.0.0.0/33".parse::<IpNet>().is_err());
        assert!("10.0.0.0".parse::<IpNet>().is_err());
    }
}
