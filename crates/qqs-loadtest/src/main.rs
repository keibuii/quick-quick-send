//! Load generator for the relay (docs/plan/test-plan.md §2, B2–B5).
//!
//! Each simulated room has one host that sends one file to N receivers; a
//! receiver that was skipped while lagging gets its gaps back through
//! `RESUME_REQUEST`. Prints one JSON line with throughput and relay cost.
#![forbid(unsafe_code)]

mod report;

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use clap::Parser;
use qqs_loadtest::api::create_room;
use qqs_loadtest::client::{Conn, Target, Transport};
use qqs_loadtest::host::Host;
use qqs_loadtest::payload::FilePlan;
use qqs_loadtest::peer::{Seat, join};
use qqs_loadtest::receiver::{Receiver, Until};
use qqs_protocol::{DEFAULT_CONTROL_FRAME_MAX, FileId, FrameLimits, MsgType};
use report::{Counters, ReceiverReport, fetch_stats, process_cpu_seconds};
use tokio::sync::{Barrier, oneshot};
use tokio::task::{JoinHandle, JoinSet};

#[derive(Debug, Parser)]
#[command(about = "QuickQuickSend relay load generator")]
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
    /// Relay stats endpoint `host:port` (plain HTTP, benchmark build only).
    #[arg(long, default_value = "localhost:9100")]
    stats: String,
    /// Create rooms with `POST /api/v1/rooms`, for a relay started with `--config`.
    #[arg(long)]
    api: bool,
    /// `Origin` sent to a relay started with `--config`.
    #[arg(long)]
    origin: Option<String>,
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
    /// The first receiver of each room reads this slowly (Mbit/s; 0 = full speed).
    #[arg(long, default_value_t = 0.0)]
    slow_receiver_mbps: f64,
    /// Send random content and check every receiver's SHA-256 (costs client CPU).
    #[arg(long)]
    verify: bool,
    /// Every receiver also pings this often (ms; 0 = off), to time control
    /// frames through the room while data flows.
    #[arg(long, default_value_t = 0)]
    probe_ms: u64,
    /// Members per room that take no file and only ping (needs --probe-ms):
    /// their round trips time the room alone, whatever the receivers do.
    #[arg(long, default_value_t = 0)]
    observers: usize,
    /// Free-form label copied into the JSON output.
    #[arg(long, default_value = "")]
    label: String,
}

impl Args {
    fn target(&self) -> Target {
        let port = match self.transport {
            Transport::Ws => self.ws_port,
            Transport::Wt => self.wt_port,
        };
        Target {
            transport: self.transport,
            addr: format!("{}:{port}", self.relay_host),
            tls: true,
            origin: self.origin.clone(),
            recv_buffer: None,
            probe_every: (self.probe_ms > 0).then(|| Duration::from_millis(self.probe_ms)),
        }
    }

    /// REST always goes to the TCP listener.
    fn api_target(&self) -> Target {
        Target {
            transport: Transport::Ws,
            addr: format!("{}:{}", self.relay_host, self.ws_port),
            ..self.target()
        }
    }
}

/// What every room of the run shares.
#[derive(Debug)]
struct RunPlan {
    args: Args,
    target: Target,
    limits: FrameLimits,
    start_line: Barrier,
}

/// What one room returns.
#[derive(Debug)]
struct RoomResult {
    receivers: Vec<ReceiverReport>,
    observer_rtts_ms: Vec<u32>,
    resent_chunks: u64,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let mut counters = Counters {
        relay_before: fetch_stats(&args.stats).await.ok(),
        ..Counters::default()
    };
    let client_cpu_before = process_cpu_seconds();
    let plan = Arc::new(RunPlan {
        target: args.target(),
        limits: FrameLimits::new(args.chunk_size, DEFAULT_CONTROL_FRAME_MAX),
        // All rooms connect first, then start sending together.
        start_line: Barrier::new(args.rooms + 1),
        args,
    });
    let mut rooms = JoinSet::new();
    for i in 0..plan.args.rooms {
        rooms.spawn(run_room(plan.clone(), i));
    }
    // A room that fails while setting up never reaches the start line, which
    // would leave every other room waiting there for ever.
    tokio::select! {
        _ = plan.start_line.wait() => {}
        Some(early) = rooms.join_next() => {
            early.context("room task")??;
            bail!("a room ended before the start line");
        }
    }
    let t0 = Instant::now();

    let (mut receivers, mut observer_rtts, mut resent_chunks) = (Vec::new(), Vec::new(), 0);
    while let Some(room) = rooms.join_next().await {
        let result = room.context("room task")??;
        receivers.extend(result.receivers);
        observer_rtts.extend(result.observer_rtts_ms);
        resent_chunks += result.resent_chunks;
    }
    let elapsed = t0.elapsed().as_secs_f64();
    counters.relay_after = fetch_stats(&plan.args.stats).await.ok();
    counters.client_cpu_pct = match (client_cpu_before, process_cpu_seconds()) {
        (Some(b), Some(a)) => (a - b) / elapsed * 100.0,
        _ => f64::NAN,
    };
    let line = report::render(
        &plan.args,
        elapsed,
        t0,
        &receivers,
        &observer_rtts,
        resent_chunks,
        &counters,
    );
    println!("{line}");
    Ok(())
}

async fn run_room(plan: Arc<RunPlan>, index: usize) -> anyhow::Result<RoomResult> {
    let args = &plan.args;
    let seat = host_seat(&plan, index).await?;
    let mut conn = Conn::connect(&plan.target, plan.limits).await?;
    join(&mut conn, &seat).await?;
    let file = FilePlan::new(
        file_id(&seat.room_code, index),
        args.size_mib * 1024 * 1024,
        args.chunk_size,
        args.verify,
    );
    let mut host = Host::new(conn, file.clone());

    let mut ready = Vec::new();
    let mut tasks = Vec::new();
    for i in 0..args.receivers {
        // The first receiver is slow when a slow rate is requested.
        let read_mbps = if i == 0 { args.slow_receiver_mbps } else { 0.0 };
        let (task, key_received) = spawn_receiver(&plan, &seat, file.clone(), read_mbps).await?;
        tasks.push(task);
        ready.push(key_received);
    }
    let mut observers = Vec::new();
    for _ in 0..args.observers {
        observers.push(spawn_observer(&plan, &seat).await?);
    }
    // Members join one at a time, so the receivers are admitted first.
    let mut members = host.admit(args.receivers + args.observers).await?;
    members.truncate(args.receivers);
    if let Err(code) = host.announce(&members).await? {
        bail!("FILE_ANNOUNCE refused: {code:?}");
    }
    host.wrap_keys(&members).await?;
    for key_received in ready {
        key_received.await.context("receiver never got KEY_WRAP")?;
    }

    plan.start_line.wait().await;
    host.send_file(args.host_mbps).await?;
    host.serve_until_verified(&members).await?;
    let mut receivers = Vec::new();
    for task in tasks {
        receivers.push(task.await??);
    }
    let mut observer_rtts_ms = Vec::new();
    for (stop, task) in observers {
        let _ = stop.send(());
        observer_rtts_ms.extend(task.await??);
    }
    Ok(RoomResult {
        receivers,
        observer_rtts_ms,
        resent_chunks: host.resent_chunks,
    })
}

async fn host_seat(plan: &RunPlan, index: usize) -> anyhow::Result<Seat> {
    if !plan.args.api {
        // The benchmark build creates a room on the host's first join.
        let code = format!("bench-{}-{index}", std::process::id());
        return Ok(Seat::host(&code, "bench"));
    }
    let room = create_room(&plan.args.api_target()).await?;
    Ok(Seat::host(&room.room_code, &room.host_token))
}

type ReceiverTask = JoinHandle<anyhow::Result<ReceiverReport>>;

/// Joins one receiver and runs it; the channel fires once it is subscribed.
async fn spawn_receiver(
    plan: &RunPlan,
    host: &Seat,
    file: FilePlan,
    read_mbps: f64,
) -> anyhow::Result<(ReceiverTask, oneshot::Receiver<()>)> {
    let mut conn = Conn::connect(&plan.target, plan.limits).await?;
    join(&mut conn, &Seat::member(&host.room_code)).await?;
    let (subscribed, key_received) = oneshot::channel();
    let task = tokio::spawn(async move {
        conn.expect(MsgType::KeyWrap).await?;
        let _ = subscribed.send(());
        let mut receiver = Receiver::new(file, read_mbps);
        receiver.run(&mut conn, Until::Verified).await?;
        Ok(ReceiverReport {
            plain_bytes: receiver.plain_bytes,
            completed: receiver.completed,
            missing_chunks: receiver.missing_chunks(),
            resume_requests: receiver.resume_requests,
            verified: receiver.verified,
            // A slow reader's PONG waits in its own socket: that is not the relay.
            control_rtts_ms: if read_mbps > 0.0 {
                Vec::new()
            } else {
                conn.control_rtts().to_vec()
            },
        })
    });
    Ok((task, key_received))
}

type ObserverTask = JoinHandle<anyhow::Result<Vec<u32>>>;

/// Joins a member that only pings, until told to stop; returns its round trips.
async fn spawn_observer(
    plan: &RunPlan,
    host: &Seat,
) -> anyhow::Result<(oneshot::Sender<()>, ObserverTask)> {
    let mut conn = Conn::connect(&plan.target, plan.limits).await?;
    join(&mut conn, &Seat::member(&host.room_code)).await?;
    let (stop, mut stopped) = oneshot::channel();
    let task = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut stopped => break,
                frame = conn.recv() => if frame.is_none() { break },
            }
        }
        Ok(conn.control_rtts().to_vec())
    });
    Ok((stop, task))
}

/// Deterministic, distinct per room and per run.
fn file_id(room_code: &str, index: usize) -> FileId {
    let mut x = room_code
        .bytes()
        .fold(index as u64 + 1, |h, b| {
            h.wrapping_mul(31).wrapping_add(u64::from(b))
        })
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ u64::from(std::process::id());
    FileId(std::array::from_fn(|_| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x as u8
    }))
}
