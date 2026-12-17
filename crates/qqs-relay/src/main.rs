//! QuicQuicSend relay — Phase 0 benchmark build.
//!
//! Implements the real data path (WS + WT transports, room actor, `KEY_WRAP`
//! subscription, zero-copy fan-out with byte-bounded per-receiver queues and
//! the lagging policy) but none of pairing, approval, quota or send policy.
//! Not for production use.
//!
//! With `--config relay.toml` the limits come from the config file (plus
//! `QQS_<SECTION>__<KEY>` overrides); listeners and TLS still use the
//! benchmark flags until the production entry point lands.
#![forbid(unsafe_code)]

#[expect(
    dead_code,
    reason = "listeners, quota, budget and invites read the rest of the config in later Phase 1 steps"
)]
mod config;
mod outbound;
mod room;
mod session;
mod stats;
mod ws;
mod wt;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use axum::Router;
use axum::routing::get;
use clap::Parser;
use qqs_protocol::{BudgetMode, DEFAULT_CONTROL_FRAME_MAX, FrameLimits, Limits};
use wtransport::{Endpoint, Identity, ServerConfig};

#[derive(Debug, Parser)]
#[command(version, about = "QuicQuicSend relay (benchmark build)")]
struct Args {
    /// `relay.toml`; when set, limits come from it instead of the flags below.
    #[arg(long, env = "QQS_CONFIG")]
    config: Option<PathBuf>,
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
    /// How long a full live subscriber may pause the file owner (ms).
    #[arg(long, env = "QQS_LAG_TIMEOUT_MS", default_value_t = 2000)]
    lag_timeout_ms: u64,
    /// Extra subject alternative names for the self-signed certificate.
    #[arg(
        long,
        env = "QQS_CERT_SANS",
        value_delimiter = ',',
        default_value = "localhost,relay"
    )]
    cert_sans: Vec<String>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let args = Args::parse();
    let tuning = match &args.config {
        Some(path) => {
            let cfg = config::Config::load(path, std::env::vars())
                .with_context(|| format!("loading {}", path.display()))?;
            tracing::info!(config = %path.display(), "config loaded");
            Tuning::from_config(&cfg)?
        }
        None => Tuning::from_args(&args),
    };

    let stats = Arc::new(stats::Stats::default());
    let frame_limits = FrameLimits::new(tuning.limits.chunk_size, tuning.control_frame_max);
    let registry = room::Registry::new(
        room::RoomConfig {
            lag_timeout: tuning.lag_timeout,
        },
        stats.clone(),
    );
    let session = session::SessionConfig {
        registry,
        stats: stats.clone(),
        per_receiver_queue: tuning.per_receiver_queue,
        limits: tuning.limits,
    };

    let identity = Identity::self_signed_builder()
        .subject_alt_names(&args.cert_sans)
        .from_now_utc()
        .validity_days(13)
        .build()
        .context("self-signed certificate")?;
    let cert = &identity.certificate_chain().as_slice()[0];
    let tls = axum_server::tls_rustls::RustlsConfig::from_der(
        vec![cert.der().to_vec()],
        identity.private_key().secret_der().to_vec(),
    )
    .await?;

    let wt_endpoint = Endpoint::server(
        ServerConfig::builder()
            .with_bind_default(args.wt_port)
            .with_identity(identity)
            .keep_alive_interval(Some(Duration::from_secs(3)))
            .build(),
    )?;

    let ws_app = Router::new()
        .route("/v1/ws", get(ws::upgrade))
        .with_state(ws::WsState {
            session: session.clone(),
            frame_limits,
        });
    let stats_app = Router::new().route(
        "/bench/stats",
        get(move || {
            let stats = stats.clone();
            async move { axum::Json(stats.snapshot()) }
        }),
    );

    tracing::info!(ws = %args.ws_addr, wt_port = args.wt_port, stats = %args.stats_addr, "relay listening");
    let ws_server = axum_server::bind_rustls(args.ws_addr, tls).serve(ws_app.into_make_service());
    let stats_server = axum::serve(
        tokio::net::TcpListener::bind(args.stats_addr).await?,
        stats_app,
    );
    tokio::select! {
        r = ws_server => r.context("websocket server")?,
        r = stats_server => r.context("stats server")?,
        () = wt::serve(wt_endpoint, session, frame_limits) => {}
        _ = tokio::signal::ctrl_c() => tracing::info!("shutting down"),
    }
    Ok(())
}

/// The knobs the benchmark data path uses, from flags or from `relay.toml`.
#[derive(Debug)]
struct Tuning {
    limits: Limits,
    control_frame_max: u32,
    per_receiver_queue: usize,
    lag_timeout: Duration,
}

impl Tuning {
    fn from_args(args: &Args) -> Self {
        Self {
            limits: session::bench_limits(args.chunk_size, 5),
            control_frame_max: DEFAULT_CONTROL_FRAME_MAX,
            per_receiver_queue: args.per_receiver_queue,
            lag_timeout: Duration::from_millis(args.lag_timeout_ms),
        }
    }

    fn from_config(cfg: &config::Config) -> anyhow::Result<Self> {
        Ok(Self {
            limits: Limits {
                mode: BudgetMode::Normal,
                max_file_size: cfg.file.max_file_size.0,
                max_files_per_room: cfg.file.max_files_per_room,
                max_room_upload: cfg.file.max_room_upload.0,
                max_receivers: cfg.room.max_receivers,
                chunk_size: u32::try_from(cfg.frame.chunk_size_max.0)?,
            },
            control_frame_max: u32::try_from(cfg.frame.control_frame_max.0)?,
            per_receiver_queue: usize::try_from(cfg.capacity.per_receiver_queue.0)?,
            lag_timeout: cfg.capacity.lag_timeout.0,
        })
    }
}
