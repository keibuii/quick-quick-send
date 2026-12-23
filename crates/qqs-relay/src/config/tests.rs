//! Loading the example config, environment overrides and validation.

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
    assert_eq!(c.transport.wt_mode, WtMode::Off);
    assert_eq!(c.frame.chunk_size_max, ByteSize(1 << 20));
    assert_eq!(c.file.max_file_size, ByteSize(2 << 30));
    assert_eq!(c.budget.monthly_egress, ByteSize(8_000_000_000_000));
    assert_eq!(c.room.max_room_lifetime, Dur(Duration::from_secs(3 * 3600)));
    assert_eq!(c.capacity.lag_timeout, Dur(Duration::from_secs(2)));
    assert_eq!(c.capacity.stall_timeout, Dur(Duration::from_secs(30)));
    assert_eq!(c.room.approval_timeout, Dur(Duration::from_secs(120)));
    assert_eq!(c.transport.idle_timeout, Dur(Duration::from_secs(45)));
    assert_eq!(
        c.monitoring.healthcheck_interval,
        Dur(Duration::from_secs(60))
    );
    assert_eq!(c.monitoring.stuck_after, Dur(Duration::from_secs(60)));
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
            ("QQS_TRANSPORT__WT_MODE", "opt_in"),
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
    assert_eq!(c.transport.wt_mode, WtMode::OptIn);
    assert_eq!(c.transport.quic.keep_alive, Dur(Duration::from_secs(5)));
    assert_eq!(c.server.public_host, "1234");
    assert_eq!(c.server.allowed_origins.len(), 2);
}

#[test]
fn the_healthcheck_url_comes_from_the_environment() {
    let c = Config::from_toml(EXAMPLE, no_env()).expect("example config");
    assert!(c.monitoring.healthcheck_url.is_empty());
    let url = "https://hc-ping.com/0b6c-secret";
    let c = Config::from_toml(EXAMPLE, env(&[("QQS_MONITORING__HEALTHCHECK_URL", url)]))
        .expect("config with url");
    assert_eq!(c.monitoring.healthcheck_url, url);
    assert!(!format!("{c:?}").contains("secret"), "the URL is printed");
}

#[test]
fn a_bad_healthcheck_url_is_refused_without_quoting_it() {
    let err = Config::from_toml(
        EXAMPLE,
        env(&[("QQS_MONITORING__HEALTHCHECK_URL", "hc-ping.com/0b6c-secret")]),
    )
    .expect_err("not a URL");
    let msg = err.to_string();
    assert!(msg.contains("monitoring.healthcheck_url"), "{msg}");
    assert!(!msg.contains("secret"), "{msg}");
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
            ("QQS_TRANSPORT__WT_MODE", "opt_in"),
            ("QQS_CAPACITY__PER_RECEIVER_QUEUE", "512KiB"),
            ("QQS_CAPACITY__PER_ROOM_INBOUND", "512KiB"),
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
        "per_room_inbound",
        "allowed_origins",
    ] {
        assert!(msg.contains(needle), "missing {needle}: {msg}");
    }
}

/// `qqs.sh update` keeps the server's own `relay.toml`, which may be older.
#[test]
fn a_config_without_the_control_egress_limit_still_loads() {
    let old: String = EXAMPLE
        .lines()
        .filter(|line| !line.starts_with("max_room_control_egress"))
        .flat_map(|line| [line, "\n"])
        .collect();
    assert_ne!(old.lines().count(), EXAMPLE.lines().count());
    let config = Config::from_toml(&old, no_env()).expect("old config");
    let current = Config::from_toml(EXAMPLE, no_env()).expect("example");
    assert_eq!(
        config.room.max_room_control_egress,
        current.room.max_room_control_egress
    );
}
