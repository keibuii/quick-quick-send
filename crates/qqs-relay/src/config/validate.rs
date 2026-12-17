//! Cross-field checks on a parsed [`Config`].

use qqs_protocol::SendPolicy;

use super::{Config, ConfigError};

impl Config {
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
