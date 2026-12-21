//! The one JSON line a run prints: throughput per receiver, plus relay cost
//! when the benchmark build's `/bench/stats` is reachable.

use std::time::Instant;

use anyhow::Context;
use serde_json::{Value, json};

use crate::Args;

/// How one receiver ended.
#[derive(Debug)]
pub struct ReceiverReport {
    pub plain_bytes: u64,
    pub completed: Option<Instant>,
    pub missing_chunks: u32,
    pub resume_requests: u32,
    pub verified: Option<bool>,
    /// `PING` → `PONG` round trips through the room, in ms.
    pub control_rtts_ms: Vec<u32>,
}

/// Relay and client counters taken before and after the run.
#[derive(Debug, Default)]
pub struct Counters {
    pub relay_before: Option<Value>,
    pub relay_after: Option<Value>,
    pub client_cpu_pct: f64,
}

pub fn render(
    args: &Args,
    elapsed_s: f64,
    t0: Instant,
    receivers: &[ReceiverReport],
    observer_rtts_ms: &[u32],
    resent_chunks: u64,
    counters: &Counters,
) -> Value {
    let mbps = receiver_mbps(receivers, t0);
    let rtts = sorted_rtts(receivers, observer_rtts_ms);
    let delta = |k: &str| match (&counters.relay_before, &counters.relay_after) {
        (Some(b), Some(a)) => a[k].as_f64().unwrap_or(0.0) - b[k].as_f64().unwrap_or(0.0),
        _ => f64::NAN,
    };
    let cpu_s = delta("cpu_user_s") + delta("cpu_sys_s");
    let out_bytes = delta("bytes_out");
    let rss = counters
        .relay_after
        .as_ref()
        .and_then(|a| a["rss_bytes"].as_f64());
    json!({
        "label": args.label,
        "transport": format!("{:?}", args.transport).to_lowercase(),
        "rooms": args.rooms,
        "receivers_per_room": args.receivers,
        "size_mib": args.size_mib,
        "chunk_size": args.chunk_size,
        "host_mbps": args.host_mbps,
        "slow_receiver_mbps": args.slow_receiver_mbps,
        "observers": args.observers,
        "verify": args.verify,
        "elapsed_s": round(elapsed_s),
        "receiver_mbps_min": round(mbps.iter().copied().fold(f64::INFINITY, f64::min)),
        "receiver_mbps_avg": round(mbps.iter().sum::<f64>() / mbps.len().max(1) as f64),
        "relay_egress_mbps": round(out_bytes * 8.0 / elapsed_s / 1e6),
        "relay_cpu_s": round(cpu_s),
        "relay_cpu_pct": round(cpu_s / elapsed_s * 100.0),
        "relay_cpu_s_per_gb_out": round(cpu_s / (out_bytes / 1e9)),
        "relay_rss_mib": rss.map(|b| round(b / 1_048_576.0)),
        "relay_skipped_mib": round(delta("bytes_skipped") / 1_048_576.0),
        "missing_chunks": receivers.iter().map(|r| u64::from(r.missing_chunks)).sum::<u64>(),
        "resent_chunks": resent_chunks,
        "resume_requests": receivers.iter().map(|r| r.resume_requests).sum::<u32>(),
        "verify_failures": receivers.iter().filter(|r| r.verified != Some(true)).count(),
        "client_cpu_pct": round(counters.client_cpu_pct),
        "control_rtt_count": rtts.len(),
        "control_rtt_ms_p50": percentile(&rtts, 0.50),
        "control_rtt_ms_p99": percentile(&rtts, 0.99),
        "control_rtt_ms_max": rtts.last(),
    })
}

fn sorted_rtts(receivers: &[ReceiverReport], observers: &[u32]) -> Vec<u32> {
    let mut all: Vec<u32> = receivers
        .iter()
        .flat_map(|r| r.control_rtts_ms.iter().copied())
        .chain(observers.iter().copied())
        .collect();
    all.sort_unstable();
    all
}

/// Nearest-rank percentile of sorted `values`; `None` when there are none.
fn percentile(values: &[u32], p: f64) -> Option<u32> {
    let rank = (p * values.len() as f64).ceil() as usize;
    values.get(rank.saturating_sub(1)).copied()
}

/// Each finished receiver's rate since the start line.
fn receiver_mbps(receivers: &[ReceiverReport], t0: Instant) -> Vec<f64> {
    receivers
        .iter()
        .filter_map(|r| {
            let secs = r.completed?.duration_since(t0).as_secs_f64();
            Some(r.plain_bytes as f64 * 8.0 / secs / 1e6)
        })
        .collect()
}

pub async fn fetch_stats(addr: &str) -> anyhow::Result<Value> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut s = tokio::net::TcpStream::connect(addr).await?;
    s.write_all(format!("GET /bench/stats HTTP/1.0\r\nHost: {addr}\r\n\r\n").as_bytes())
        .await?;
    let mut body = String::new();
    s.read_to_string(&mut body).await?;
    let json = body.split_once("\r\n\r\n").context("bad http response")?.1;
    Ok(serde_json::from_str(json)?)
}

/// User + system CPU seconds of this process (Linux `/proc`, `USER_HZ` = 100).
pub fn process_cpu_seconds() -> Option<f64> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    let utime: f64 = fields.get(11)?.parse().ok()?;
    let stime: f64 = fields.get(12)?.parse().ok()?;
    Some((utime + stime) / 100.0)
}

fn round(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

#[cfg(test)]
mod tests {
    use super::percentile;

    #[test]
    fn nearest_rank_percentiles() {
        let values: Vec<u32> = (1..=100).collect();
        assert_eq!(percentile(&values, 0.50), Some(50));
        assert_eq!(percentile(&values, 0.99), Some(99));
        assert_eq!(percentile(&[7], 0.99), Some(7));
        assert_eq!(percentile(&[], 0.5), None);
    }
}
