//! Cross-field checks on a parsed [`Config`].

use qqs_protocol::SendPolicy;

use super::{Config, ConfigError, WtMode};

/// Every failed check, so one run reports all problems at once.
#[derive(Debug, Default)]
struct Problems(Vec<String>);

impl Problems {
    fn check(&mut self, ok: bool, message: &str) {
        if !ok {
            self.0.push(message.to_owned());
        }
    }

    fn into_result(self) -> Result<(), ConfigError> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(ConfigError::Invalid(self.0.join("; ")))
        }
    }
}

impl Config {
    /// Cross-field checks that types alone cannot express.
    pub fn validate(&self) -> Result<(), ConfigError> {
        let mut p = Problems::default();
        self.check_frame(&mut p);
        self.check_file(&mut p);
        self.check_room(&mut p);
        self.check_durations(&mut p);
        self.check_capacity(&mut p);
        self.check_bandwidth(&mut p);
        self.check_budget(&mut p);
        self.check_per_ip(&mut p);
        self.check_server_and_runtime(&mut p);
        self.check_monitoring(&mut p);
        p.into_result()
    }

    fn check_frame(&self, p: &mut Problems) {
        let f = &self.frame;
        p.check(
            f.chunk_size_min.0 > 0 && f.chunk_size_min <= f.chunk_size_max,
            "frame.chunk_size_min must be > 0 and <= frame.chunk_size_max",
        );
        p.check(
            u32::try_from(f.chunk_size_max.0).is_ok(),
            "frame.chunk_size_max must fit the u32 frame length",
        );
        p.check(
            f.control_frame_max.0 > 0 && f.control_frame_max <= f.chunk_size_max,
            "frame.control_frame_max must be > 0 and <= frame.chunk_size_max",
        );
    }

    fn check_file(&self, p: &mut Problems) {
        let file = &self.file;
        p.check(file.max_file_size.0 > 0, "file.max_file_size must be > 0");
        p.check(
            file.max_file_size <= file.max_room_upload,
            "file.max_file_size must be <= file.max_room_upload",
        );
        p.check(
            file.max_files_per_room > 0,
            "file.max_files_per_room must be > 0",
        );
        p.check(
            (0.0..=10.0).contains(&file.retransmit_allowance),
            "file.retransmit_allowance must be in [0, 10]",
        );
    }

    fn check_room(&self, p: &mut Problems) {
        let room = &self.room;
        p.check(room.max_receivers > 0, "room.max_receivers must be > 0");
        p.check(
            room.max_concurrent_senders > 0,
            "room.max_concurrent_senders must be > 0",
        );
        // One full room's manifests must fit several times over.
        p.check(
            room.max_room_control_egress.0 >= 4 << 20,
            "room.max_room_control_egress must be >= 4MiB",
        );
        // One pairing takes a PAKE_MSG and a KEY_CONFIRM.
        p.check(
            room.max_pairing_frames >= 2,
            "room.max_pairing_frames must be >= 2",
        );
        p.check(
            room.default_send_policy != SendPolicy::Mesh,
            "room.default_send_policy = \"mesh\" is not supported yet (ADR-0007)",
        );
    }

    fn check_durations(&self, p: &mut Problems) {
        let room = &self.room;
        for (name, d) in [
            ("room.max_room_lifetime", room.max_room_lifetime),
            ("room.idle_ttl", room.idle_ttl),
            ("room.disconnect_grace", room.disconnect_grace),
            ("room.approval_timeout", room.approval_timeout),
            ("capacity.lag_timeout", self.capacity.lag_timeout),
            ("capacity.stall_timeout", self.capacity.stall_timeout),
            ("transport.idle_timeout", self.transport.idle_timeout),
            ("budget.persist_interval", self.budget.persist_interval),
            (
                "transport.quic.max_idle_timeout",
                self.transport.quic.max_idle_timeout,
            ),
            ("transport.quic.keep_alive", self.transport.quic.keep_alive),
        ] {
            p.check(!d.0.is_zero(), &format!("{name} must be > 0"));
        }
        p.check(
            self.capacity.lag_timeout < self.capacity.stall_timeout,
            "capacity.lag_timeout must be < capacity.stall_timeout",
        );
        p.check(
            room.idle_ttl <= room.max_room_lifetime,
            "room.idle_ttl must be <= room.max_room_lifetime",
        );
        p.check(
            self.transport.quic.keep_alive < self.transport.quic.max_idle_timeout,
            "transport.quic.keep_alive must be < transport.quic.max_idle_timeout",
        );
    }

    fn check_capacity(&self, p: &mut Problems) {
        let cap = &self.capacity;
        p.check(
            cap.max_connections > 0,
            "capacity.max_connections must be > 0",
        );
        p.check(cap.max_rooms > 0, "capacity.max_rooms must be > 0");
        p.check(
            cap.max_active_transfer_rooms > 0 && cap.max_active_transfer_rooms <= cap.max_rooms,
            "capacity.max_active_transfer_rooms must be in [1, capacity.max_rooms]",
        );
        p.check(
            cap.per_receiver_queue >= self.frame.chunk_size_max,
            "capacity.per_receiver_queue must hold at least one frame.chunk_size_max",
        );
        p.check(
            cap.global_buffer >= cap.per_receiver_queue,
            "capacity.global_buffer must be >= capacity.per_receiver_queue",
        );
        p.check(
            cap.per_room_inbound >= self.frame.chunk_size_max
                && cap.per_room_inbound <= cap.global_buffer
                && u32::try_from(cap.per_room_inbound.0).is_ok(),
            "capacity.per_room_inbound must be in [frame.chunk_size_max, capacity.global_buffer] and below 4 GiB",
        );
        p.check(
            usize::try_from(cap.global_buffer.0).is_ok(),
            "capacity.global_buffer does not fit in memory on this platform",
        );
    }

    fn check_bandwidth(&self, p: &mut Problems) {
        let bw = &self.bandwidth;
        p.check(
            bw.global_egress.0 > 0,
            "bandwidth.global_egress must be > 0",
        );
        p.check(
            bw.room_egress_max.0 > 0 && bw.room_egress_max <= bw.global_egress,
            "bandwidth.room_egress_max must be in (0, bandwidth.global_egress]",
        );
    }

    fn check_budget(&self, p: &mut Problems) {
        let b = &self.budget;
        p.check(
            b.daily_egress.0 > 0 && b.daily_egress <= b.monthly_egress,
            "budget.daily_egress must be in (0, budget.monthly_egress]",
        );
        p.check(
            0.0 < b.soft_threshold && b.soft_threshold < b.hard_threshold,
            "budget thresholds must satisfy 0 < soft_threshold < hard_threshold",
        );
        p.check(
            b.hard_threshold <= 1.0,
            "budget.hard_threshold must be <= 1.0",
        );
        p.check(
            (1..=28).contains(&b.billing_cycle_day),
            "budget.billing_cycle_day must be in [1, 28] so every month has it",
        );
        p.check(
            jiff::tz::TimeZone::get(&b.timezone).is_ok(),
            "budget.timezone must be an IANA time zone name",
        );
        self.check_saver(p);
    }

    fn check_saver(&self, p: &mut Problems) {
        let b = &self.budget;
        p.check(
            b.saver_max_file_size.0 > 0 && b.saver_max_file_size <= self.file.max_file_size,
            "budget.saver_max_file_size must be in (0, file.max_file_size]",
        );
        p.check(
            (1..=self.room.max_receivers).contains(&b.saver_max_receivers),
            "budget.saver_max_receivers must be in [1, room.max_receivers]",
        );
        p.check(
            b.saver_max_room_upload >= b.saver_max_file_size
                && b.saver_max_room_upload <= self.file.max_room_upload,
            "budget.saver_max_room_upload must be in \
             [budget.saver_max_file_size, file.max_room_upload]",
        );
    }

    fn check_per_ip(&self, p: &mut Problems) {
        let ip = &self.per_ip;
        p.check(ip.max_open_rooms > 0, "per_ip.max_open_rooms must be > 0");
        p.check(
            (1..=ip.ipv6_48_factor).contains(&ip.ipv6_56_factor),
            "per_ip: 1 <= ipv6_56_factor <= ipv6_48_factor (a /48 holds the /56)",
        );
        p.check(
            ip.max_connections > 0 && ip.max_connections <= self.capacity.max_connections,
            "per_ip.max_connections must be in [1, capacity.max_connections]",
        );
        p.check(ip.daily_upload.0 > 0, "per_ip.daily_upload must be > 0");
        p.check(ip.daily_egress.0 > 0, "per_ip.daily_egress must be > 0");
    }

    fn check_server_and_runtime(&self, p: &mut Problems) {
        let s = &self.server;
        p.check(
            !s.public_host.is_empty(),
            "server.public_host must not be empty",
        );
        p.check(
            !s.allowed_origins.is_empty(),
            "server.allowed_origins must not be empty",
        );
        p.check(
            s.tls || self.transport.wt_mode == WtMode::Off,
            "server.tls = false needs transport.wt_mode = \"off\": WebTransport always uses TLS",
        );
        for origin in &s.allowed_origins {
            p.check(
                is_origin(origin),
                &format!("server.allowed_origins: {origin:?} is not a scheme://host[:port] origin"),
            );
        }
        p.check(
            self.runtime.worker_threads > 0,
            "runtime.worker_threads must be > 0",
        );
    }

    fn check_monitoring(&self, p: &mut Problems) {
        let m = &self.monitoring;
        // The URL is a secret: the message must not quote it.
        p.check(
            m.healthcheck_url.is_empty()
                || crate::healthcheck::ping_url(&m.healthcheck_url).is_some(),
            "monitoring.healthcheck_url must be empty or an http(s) URL",
        );
        p.check(
            m.healthcheck_interval.0 >= MIN_HEALTHCHECK_INTERVAL,
            "monitoring.healthcheck_interval must be at least 10s",
        );
    }
}

/// healthchecks.io refuses pings that come much faster.
const MIN_HEALTHCHECK_INTERVAL: std::time::Duration = std::time::Duration::from_secs(10);

/// `https://host[:port]` (or `http://` for local development), no path.
fn is_origin(s: &str) -> bool {
    let rest = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"));
    rest.is_some_and(|r| !r.is_empty() && !r.contains('/'))
}
