//! Byte counters and process CPU / memory for benchmarks (`GET /bench/stats`).

use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Default)]
pub struct Stats {
    bytes_in: AtomicU64,
    bytes_out: AtomicU64,
    bytes_skipped: AtomicU64,
}

impl Stats {
    pub fn add_in(&self, n: usize) {
        self.bytes_in.fetch_add(n as u64, Ordering::Relaxed);
    }

    pub fn add_out(&self, n: usize) {
        self.bytes_out.fetch_add(n as u64, Ordering::Relaxed);
    }

    /// Broadcast bytes not queued for a lagging subscriber.
    pub fn add_skipped(&self, n: usize) {
        self.bytes_skipped.fetch_add(n as u64, Ordering::Relaxed);
    }

    #[must_use]
    pub fn snapshot(&self) -> serde_json::Value {
        let (cpu_user_s, cpu_sys_s) = process_cpu_seconds().unwrap_or((-1.0, -1.0));
        serde_json::json!({
            "bytes_in": self.bytes_in.load(Ordering::Relaxed),
            "bytes_out": self.bytes_out.load(Ordering::Relaxed),
            "bytes_skipped": self.bytes_skipped.load(Ordering::Relaxed),
            "cpu_user_s": cpu_user_s,
            "cpu_sys_s": cpu_sys_s,
            "rss_bytes": process_rss_bytes().unwrap_or(0),
        })
    }
}

/// User and system CPU seconds of this process, from `/proc/self/stat`
/// (Linux only; clock ticks assumed to be 100 Hz, the Linux default `USER_HZ`).
fn process_cpu_seconds() -> Option<(f64, f64)> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    // Fields after the parenthesised command name; utime and stime are fields 14 and 15.
    let rest = stat.rsplit_once(')')?.1;
    let fields: Vec<&str> = rest.split_whitespace().collect();
    let utime: f64 = fields.get(11)?.parse().ok()?;
    let stime: f64 = fields.get(12)?.parse().ok()?;
    Some((utime / 100.0, stime / 100.0))
}

fn process_rss_bytes() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|l| l.starts_with("VmRSS:"))?;
    let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kib * 1024)
}
