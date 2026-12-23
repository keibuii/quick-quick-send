//! Benchmark entry point (no `--config`): flags only, a self-signed
//! certificate, rooms opened by the host's `JOIN_ROOM` and no `Origin`
//! checks, so `deploy/bench` and `qqs-loadtest` run without setup.
//! Not for production use.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use axum::Router;
use axum::routing::get;
use qqs_protocol::{DEFAULT_CONTROL_FRAME_MAX, FrameLimits};
use wtransport::{Endpoint, ServerConfig};

use crate::quota::{EgressPacer, Quotas};
use crate::room::{Admission, FileLimits, Registry, RegistryConfig, RoomConfig, SaverLimits};
use crate::session::SessionConfig;
use crate::stats::Stats;
use crate::tls::Tls;
use crate::ws::{self, WsState};
use crate::wt;

/// Receivers per room announced by the benchmark relay.
const MAX_RECEIVERS: u32 = 5;
/// Rooms the benchmark relay keeps open at once.
const MAX_ROOMS: usize = 1000;
/// As `capacity.per_room_inbound` in the sample config.
const ROOM_INBOUND: u32 = 8 << 20;
const IDLE_TTL: Duration = Duration::from_secs(15 * 60);
const WT_KEEP_ALIVE: Duration = Duration::from_secs(3);
/// Short, so seats of finished load-test runs are released quickly.
const DISCONNECT_GRACE: Duration = Duration::from_secs(5);
const MAX_LIFETIME: Duration = Duration::from_secs(24 * 3600);
/// Simulated receivers send nothing until the file is done, and a benchmark
/// measures throughput, not dead-peer detection.
const BENCH_IDLE_TIMEOUT: Duration = Duration::from_secs(3600);

#[derive(Debug, clap::Args)]
pub struct BenchArgs {
    /// TCP address for WebSocket over TLS (`wss://<addr>/v1/ws`).
    #[arg(long, env = "QQS_WS_ADDR", default_value = "0.0.0.0:8443")]
    ws_addr: SocketAddr,
    /// UDP port for WebTransport (`https://<host>:<port>/v1/wt`).
    #[arg(long, env = "QQS_WT_PORT", default_value_t = 4433)]
    wt_port: u16,
    /// Plain-HTTP address for `GET /bench/stats` (internal only).
    #[arg(long, env = "QQS_STATS_ADDR", default_value = "0.0.0.0:9100")]
    stats_addr: SocketAddr,
    /// `limits.chunk_size` (bytes).
    #[arg(long, env = "QQS_CHUNK_SIZE", default_value_t = 1024 * 1024)]
    chunk_size: u32,
    /// `limits.per_receiver_queue` (bytes).
    #[arg(long, env = "QQS_PER_RECEIVER_QUEUE", default_value_t = 4 * 1024 * 1024)]
    per_receiver_queue: usize,
    /// Relay-wide egress rate shared by sending rooms (Mbit/s); unlimited if unset.
    #[arg(long, env = "QQS_GLOBAL_EGRESS_MBIT")]
    global_egress_mbit: Option<u64>,
    /// One room's egress cap (Mbit/s); defaults to the global rate.
    #[arg(long, env = "QQS_ROOM_EGRESS_MBIT", requires = "global_egress_mbit")]
    room_egress_mbit: Option<u64>,
    /// How long a full live subscriber may pause the file owner (ms).
    #[arg(long, env = "QQS_LAG_TIMEOUT_MS", default_value_t = 2000)]
    lag_timeout_ms: u64,
    /// Subject alternative names for the self-signed certificate.
    #[arg(
        long,
        env = "QQS_CERT_SANS",
        value_delimiter = ',',
        default_value = "localhost,relay"
    )]
    pub cert_sans: Vec<String>,
}

pub async fn run(args: BenchArgs) -> anyhow::Result<()> {
    let stats = Arc::new(Stats::default());
    let frame_limits = FrameLimits::new(args.chunk_size, DEFAULT_CONTROL_FRAME_MAX);
    let quotas = Quotas {
        egress: Arc::new(egress_pacer(&args)),
        ..Quotas::unlimited()
    };
    let session = SessionConfig {
        registry: registry(&args, stats.clone(), quotas.clone()),
        stats: stats.clone(),
        quotas,
        per_receiver_queue: args.per_receiver_queue,
        idle_timeout: BENCH_IDLE_TIMEOUT,
    };
    let tls = Tls::self_signed(&args.cert_sans).await?;
    let wt_endpoint = Endpoint::server(
        ServerConfig::builder()
            .with_bind_default(args.wt_port)
            .with_identity(tls.identity)
            .keep_alive_interval(Some(WT_KEEP_ALIVE))
            .build(),
    )?;

    let ws_app = Router::new()
        .route("/v1/ws", get(ws::upgrade))
        .with_state(WsState {
            session: session.clone(),
            frame_limits,
        });
    let stats_app = stats_router(stats);

    tracing::info!(
        ws = %args.ws_addr,
        wt_port = args.wt_port,
        stats = %args.stats_addr,
        "benchmark relay listening"
    );
    let ws_server = axum_server::bind_rustls(args.ws_addr, tls.rustls)
        .serve(ws_app.into_make_service_with_connect_info::<SocketAddr>());
    let stats_server = axum::serve(
        tokio::net::TcpListener::bind(args.stats_addr).await?,
        stats_app,
    );
    tokio::select! {
        r = ws_server => r.context("websocket server")?,
        r = stats_server => r.context("stats server")?,
        () = wt::serve(wt_endpoint, session, frame_limits, None) => {}
        _ = tokio::signal::ctrl_c() => tracing::info!("shutting down"),
    }
    Ok(())
}

/// Rooms open on the host's `JOIN_ROOM`, so the load generator needs no REST call.
fn registry(args: &BenchArgs, stats: Arc<Stats>, quotas: Quotas) -> Registry {
    let config = RegistryConfig {
        room: RoomConfig {
            lag_timeout: Duration::from_millis(args.lag_timeout_ms),
            stall_timeout: BENCH_IDLE_TIMEOUT,
            idle_ttl: IDLE_TTL,
            disconnect_grace: DISCONNECT_GRACE,
            approval_timeout: MAX_LIFETIME,
            max_lifetime: MAX_LIFETIME,
            max_receivers: MAX_RECEIVERS,
            max_pake_failures: u32::MAX,
            max_pairing_frames: u32::MAX,
            max_concurrent_senders: u32::MAX,
            max_invites: 0,
            files: FileLimits {
                max_file_size: u64::MAX,
                max_files: u32::MAX,
                max_room_upload: u64::MAX,
                chunk_size_min: 1,
                chunk_size_max: args.chunk_size,
            },
            max_room_egress: u64::MAX,
            max_room_control_egress: u64::MAX,
            retransmit_allowance: f64::MAX,
        },
        saver: SaverLimits {
            max_file_size: u64::MAX,
            max_receivers: MAX_RECEIVERS,
            max_room_upload: u64::MAX,
        },
        max_rooms: MAX_ROOMS,
        admission: Admission::OpenOnHostJoin,
        room_inbound: ROOM_INBOUND,
    };
    Registry::new(config, stats, quotas)
}

fn egress_pacer(args: &BenchArgs) -> EgressPacer {
    let Some(global_mbit) = args.global_egress_mbit else {
        return EgressPacer::unlimited();
    };
    let room_mbit = args.room_egress_mbit.unwrap_or(global_mbit);
    let bytes_per_sec = |mbit: u64| mbit.saturating_mul(1_000_000) / 8;
    EgressPacer::new(bytes_per_sec(global_mbit), bytes_per_sec(room_mbit))
}

/// `GET /bench/stats`: counters plus process CPU and memory, as JSON.
fn stats_router(stats: Arc<Stats>) -> Router {
    Router::new().route(
        "/bench/stats",
        get(move || {
            let stats = stats.clone();
            async move { axum::Json(stats.snapshot()) }
        }),
    )
}
