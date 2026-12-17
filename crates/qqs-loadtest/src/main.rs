//! Load generator for the relay (docs/plan/test-plan.md §2, B2–B5).
//!
//! Each simulated room has one host that sends one file to N receivers through
//! the real relay path: HELLO → JOIN_ROOM → FILE_ANNOUNCE → KEY_WRAP →
//! DATA_CHUNK… → FILE_DONE. Payloads are random bytes shaped like sealed chunks;
//! no real crypto runs. Prints one JSON line with throughput and relay cost.
#![forbid(unsafe_code)]

mod client;

use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use bytes::{Bytes, BytesMut};
use clap::Parser;
use client::{Conn, Transport};
use qqs_protocol::{
    ControlMessage, DEFAULT_CONTROL_FRAME_MAX, DataChunk, FileAnnounce, FileDone, FileId, Frame,
    FrameLimits, Hello, JoinRoom, KeyWrap, Message, MsgType, PROTOCOL_VERSION, PeerApprove, Role,
    TAG_LEN, WrapAlg,
};
use tokio::sync::{Barrier, oneshot};

#[derive(Debug, Parser)]
#[command(about = "QuicQuicSend relay load generator")]
struct Args {
    #[arg(long, value_enum, default_value = "ws")]
    transport: Transport,
    /// Relay host name.
    #[arg(long, default_value = "localhost")]
    relay_host: String,
    /// Relay WebSocket port (TCP).
    #[arg(long, default_value_t = 8443)]
    ws_port: u16,
    /// Relay WebTransport port (UDP).
    #[arg(long, default_value_t = 4433)]
    wt_port: u16,
    /// Relay stats endpoint `host:port` (plain HTTP).
    #[arg(long, default_value = "localhost:9100")]
    stats: String,
    #[arg(long, default_value_t = 1)]
    rooms: usize,
    #[arg(long, default_value_t = 1)]
    receivers: usize,
    /// File size per room, in MiB.
    #[arg(long, default_value_t = 256)]
    size_mib: u64,
    /// Plaintext chunk size in bytes.
    #[arg(long, default_value_t = 1024 * 1024)]
    chunk_size: u32,
    /// Cap each host's upload at this many Mbit/s (0 = unlimited).
    #[arg(long, default_value_t = 0.0)]
    host_mbps: f64,
    /// Receivers that read this slowly (Mbit/s) to exercise the lagging path (0 = full speed).
    #[arg(long, default_value_t = 0.0)]
    slow_receiver_mbps: f64,
    /// Free-form label copied into the JSON output.
    #[arg(long, default_value = "")]
    label: String,
}

#[derive(Debug)]
struct ReceiverResult {
    chunks: u32,
    bytes: u64,
    finished: Instant,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let limits = FrameLimits::new(args.chunk_size, DEFAULT_CONTROL_FRAME_MAX);
    let port = match args.transport {
        Transport::Ws => args.ws_port,
        Transport::Wt => args.wt_port,
    };
    let relay = format!("{}:{port}", args.relay_host);
    let before = fetch_stats(&args.stats).await.ok();
    let client_cpu_before = process_cpu_seconds();

    // All rooms connect first, then start sending together.
    let start_line = std::sync::Arc::new(Barrier::new(args.rooms + 1));
    let run_id = std::process::id();
    let mut rooms = Vec::new();
    for i in 0..args.rooms {
        let code = format!("bench-{run_id}-{i}");
        rooms.push(tokio::spawn(run_room(
            code,
            args.transport,
            relay.clone(),
            limits,
            args.receivers,
            args.size_mib * 1024 * 1024,
            args.chunk_size,
            args.host_mbps,
            args.slow_receiver_mbps,
            start_line.clone(),
        )));
    }
    start_line.wait().await;
    let t0 = Instant::now();

    let mut results = Vec::new();
    for r in rooms {
        results.extend(r.await.context("room task")??);
    }
    let elapsed = t0.elapsed().as_secs_f64();
    let after = fetch_stats(&args.stats).await.ok();
    let client_cpu = match (client_cpu_before, process_cpu_seconds()) {
        (Some(b), Some(a)) => (a - b) / elapsed * 100.0,
        _ => f64::NAN,
    };

    let size = args.size_mib * 1024 * 1024;
    let total_chunks = size.div_ceil(u64::from(args.chunk_size));
    let mbps: Vec<f64> = results
        .iter()
        .map(|r| r.bytes as f64 * 8.0 / r.finished.duration_since(t0).as_secs_f64() / 1e6)
        .collect();
    let missing: u64 = results
        .iter()
        .map(|r| total_chunks - u64::from(r.chunks))
        .sum();
    let delta = |k: &str| match (&before, &after) {
        (Some(b), Some(a)) => a[k].as_f64().unwrap_or(0.0) - b[k].as_f64().unwrap_or(0.0),
        _ => f64::NAN,
    };
    let cpu_s = delta("cpu_user_s") + delta("cpu_sys_s");
    let out_bytes = delta("bytes_out");
    let report = serde_json::json!({
        "label": args.label,
        "transport": format!("{:?}", args.transport).to_lowercase(),
        "rooms": args.rooms,
        "receivers_per_room": args.receivers,
        "size_mib": args.size_mib,
        "chunk_size": args.chunk_size,
        "host_mbps": args.host_mbps,
        "slow_receiver_mbps": args.slow_receiver_mbps,
        "elapsed_s": round(elapsed),
        "receiver_mbps_min": round(mbps.iter().copied().fold(f64::INFINITY, f64::min)),
        "receiver_mbps_avg": round(mbps.iter().sum::<f64>() / mbps.len().max(1) as f64),
        "relay_egress_mbps": round(out_bytes * 8.0 / elapsed / 1e6),
        "relay_cpu_s": round(cpu_s),
        "relay_cpu_pct": round(cpu_s / elapsed * 100.0),
        "relay_cpu_s_per_gb_out": round(cpu_s / (out_bytes / 1e9)),
        "relay_rss_mib": after.as_ref().and_then(|a| a["rss_bytes"].as_f64()).map(|b| round(b / 1048576.0)),
        "relay_skipped_mib": round(delta("bytes_skipped") / 1048576.0),
        "missing_chunks": missing,
        "client_cpu_pct": round(client_cpu),
    });
    println!("{report}");
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn run_room(
    code: String,
    transport: Transport,
    relay: String,
    limits: FrameLimits,
    receivers: usize,
    size: u64,
    chunk_size: u32,
    host_mbps: f64,
    slow_receiver_mbps: f64,
    start_line: std::sync::Arc<Barrier>,
) -> anyhow::Result<Vec<ReceiverResult>> {
    let mut host = Conn::connect(transport, &relay, limits).await?;
    handshake(&mut host, &code, Role::Host).await?;

    let file_id =
        FileId(rand_bytes::<16>(code.bytes().fold(0u64, |h, b| {
            h.wrapping_mul(31).wrapping_add(u64::from(b))
        })));
    let total_chunks = u32::try_from(size.div_ceil(u64::from(chunk_size)))?;

    let mut ready = Vec::new();
    let mut tasks = Vec::new();
    for i in 0..receivers {
        let mut conn = Conn::connect(transport, &relay, limits).await?;
        handshake(&mut conn, &code, Role::Member).await?;
        let (ready_tx, ready_rx) = oneshot::channel();
        ready.push(ready_rx);
        // The first receiver is slow when a slow rate is requested.
        let pace = if i == 0 { slow_receiver_mbps } else { 0.0 };
        tasks.push(tokio::spawn(receive(
            conn,
            file_id,
            total_chunks,
            pace,
            ready_tx,
        )));
    }

    let mut members = Vec::new();
    while members.len() < receivers {
        let f = host.expect(MsgType::PeerJoined).await?;
        if let Ok(Message::Control(ControlMessage::PeerJoined(p))) = f.message() {
            members.push(p.peer_id);
        }
    }
    // The relay forwards nothing but pairing to a member until the host approves it.
    let approve = ControlMessage::PeerApprove(PeerApprove { approved: true });
    for &m in &members {
        host.send(&Frame::control(m, &approve)).await?;
    }
    let announce = ControlMessage::FileAnnounce(FileAnnounce {
        file_id,
        size,
        chunk_size,
        total_chunks,
        targets: members.clone(),
    });
    host.send(&Frame::control(0, &announce)).await?;
    host.expect(MsgType::FileAnnounceAck).await?;
    for &m in &members {
        let wrap = KeyWrap {
            file_id,
            wrap_alg: WrapAlg::PairKey,
            sealed: Bytes::from(vec![7u8; 60]),
        };
        let mut buf = BytesMut::new();
        wrap.encode(&mut buf);
        host.send(&Frame::new(MsgType::KeyWrap, m, buf.freeze()))
            .await?;
    }
    for r in ready {
        r.await.context("receiver never got KEY_WRAP")?;
    }

    start_line.wait().await;
    let t0 = Instant::now();
    let sealed = Bytes::from(vec![0x5a; chunk_size as usize + TAG_LEN]);
    let mut sent = 0u64;
    for index in 0..total_chunks {
        let plain = (size - sent).min(u64::from(chunk_size));
        let chunk = DataChunk {
            file_id,
            chunk_index: index,
            sealed: sealed.slice(..plain as usize + TAG_LEN),
        };
        host.send(&Frame::data_chunk(0, &chunk)).await?;
        sent += plain;
        pace(t0, sent, host_mbps).await;
    }
    let done = FileDone {
        file_id,
        sealed: Bytes::from(vec![0u8; 48]),
    };
    let mut buf = BytesMut::new();
    done.encode(&mut buf);
    host.send(&Frame::new(MsgType::FileDone, 0, buf.freeze()))
        .await?;

    let mut results = Vec::new();
    for t in tasks {
        results.push(t.await??);
    }
    Ok(results)
}

async fn handshake(conn: &mut Conn, code: &str, role: Role) -> anyhow::Result<()> {
    let hello = ControlMessage::Hello(Hello {
        protocol_version: PROTOCOL_VERSION,
        capabilities: vec![],
        client: Some("qqs-loadtest".into()),
        server: None,
    });
    conn.send(&Frame::control(0, &hello)).await?;
    conn.expect(MsgType::Hello).await?;
    let join = ControlMessage::JoinRoom(JoinRoom {
        room_code: code.into(),
        role,
        device_name: "loadtest".into(),
        host_token: (role == Role::Host).then(|| "bench".into()),
        invite_id: None,
        session_token: None,
    });
    conn.send(&Frame::control(0, &join)).await?;
    conn.expect(MsgType::RoomJoined).await?;
    Ok(())
}

/// Counts chunks until all have arrived, or the stream goes quiet after FILE_DONE.
async fn receive(
    mut conn: Conn,
    file_id: FileId,
    total_chunks: u32,
    read_mbps: f64,
    ready: oneshot::Sender<()>,
) -> anyhow::Result<ReceiverResult> {
    conn.expect(MsgType::KeyWrap).await?;
    let _ = ready.send(());
    let (mut chunks, mut bytes, mut done) = (0u32, 0u64, false);
    let mut finished = Instant::now();
    let mut first: Option<Instant> = None;
    loop {
        let idle = if done {
            Duration::from_secs(3)
        } else {
            Duration::from_secs(60)
        };
        let Ok(next) = tokio::time::timeout(idle, conn.recv()).await else {
            if done {
                break;
            }
            bail!("receiver stalled with {chunks}/{total_chunks} chunks");
        };
        let Some(frame) = next else { break };
        match frame.message() {
            Ok(Message::DataChunk(c)) if c.file_id == file_id => {
                chunks += 1;
                bytes += (c.sealed.len() - TAG_LEN) as u64;
                finished = Instant::now();
                pace(*first.get_or_insert(finished), bytes, read_mbps).await;
                if chunks == total_chunks {
                    break;
                }
            }
            Ok(Message::FileDone(_)) => done = true,
            _ => {}
        }
    }
    Ok(ReceiverResult {
        chunks,
        bytes,
        finished,
    })
}

/// Sleeps so that `bytes` since `t0` do not exceed `mbps` (0 = no limit).
async fn pace(t0: Instant, bytes: u64, mbps: f64) {
    if mbps > 0.0 {
        let due = t0 + Duration::from_secs_f64(bytes as f64 * 8.0 / (mbps * 1e6));
        tokio::time::sleep_until(due.into()).await;
    }
}

async fn fetch_stats(addr: &str) -> anyhow::Result<serde_json::Value> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut s = tokio::net::TcpStream::connect(addr).await?;
    s.write_all(format!("GET /bench/stats HTTP/1.0\r\nHost: {addr}\r\n\r\n").as_bytes())
        .await?;
    let mut body = String::new();
    s.read_to_string(&mut body).await?;
    let json = body.split_once("\r\n\r\n").context("bad http response")?.1;
    Ok(serde_json::from_str(json)?)
}

/// Deterministic filler; IDs only need to differ between rooms.
fn rand_bytes<const N: usize>(seed: u64) -> [u8; N] {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ u64::from(std::process::id());
    std::array::from_fn(|_| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x as u8
    })
}

/// User + system CPU seconds of this process (Linux `/proc`, `USER_HZ` = 100).
fn process_cpu_seconds() -> Option<f64> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    let utime: f64 = fields.get(11)?.parse().ok()?;
    let stime: f64 = fields.get(12)?.parse().ok()?;
    Some((utime + stime) / 100.0)
}

fn round(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}
