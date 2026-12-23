//! Production entry point: everything comes from `relay.toml`.

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::Context;
use axum::Router;
use axum_server::tls_rustls::RustlsConfig;
use qqs_protocol::FrameLimits;
use tokio::signal::unix::{SignalKind, signal};
use wtransport::{Endpoint, ServerConfig};

use crate::config::{Config, Monitoring, PerIp, Rate, WtMode};
use crate::healthcheck;
use crate::http::{self, ApiState, HttpState, OpsState};
use crate::origin::OriginPolicy;
use crate::quota::{
    BudgetLimits, BudgetManager, ConnectionGate, EgressPacer, IpLimits, Ipv6Blocks, QuotaManager,
    Quotas, RatePolicy, TransferCapacity,
};
use crate::room::{Admission, FileLimits, Registry, RegistryConfig, RoomConfig, SaverLimits};
use crate::session::SessionConfig;
use crate::stats::Stats;
use crate::tls::Tls;
use crate::ws::WsState;
use crate::wt;

/// Everything the listeners share, built from config before any socket opens.
#[derive(Debug)]
pub struct App {
    pub http: HttpState,
    pub session: SessionConfig,
    pub frame_limits: FrameLimits,
    pub quotas: Quotas,
}

pub fn build(config: &Config) -> anyhow::Result<App> {
    let stats = Arc::new(Stats::default());
    let quotas = quotas(config)?;
    let registry = Registry::new(registry_config(config)?, stats.clone(), quotas.clone());
    let frame_limits = FrameLimits::new(
        u32::try_from(config.frame.chunk_size_max.0)?,
        u32::try_from(config.frame.control_frame_max.0)?,
    );
    let session = SessionConfig {
        registry: registry.clone(),
        stats: stats.clone(),
        quotas: quotas.clone(),
        per_receiver_queue: usize::try_from(config.capacity.per_receiver_queue.0)?,
        idle_timeout: config.transport.idle_timeout.0,
    };
    let http = HttpState {
        api: ApiState::new(config, registry.clone(), quotas.clone()),
        ops: OpsState {
            registry,
            stats,
            budget: quotas.budget.clone(),
            connections: quotas.connections.clone(),
            transfers: quotas.transfers.clone(),
            metrics_allow: config.server.metrics_allow.clone().into(),
            stuck_after: config.monitoring.stuck_after.0,
        },
        ws: WsState {
            session: session.clone(),
            frame_limits,
        },
        origins: OriginPolicy::new(&config.server.allowed_origins),
        trusted_proxies: config.server.trusted_proxies.clone().into(),
    };
    Ok(App {
        http,
        session,
        frame_limits,
        quotas,
    })
}

/// Serves until asked to stop. Without `tls` a reverse proxy does HTTPS.
pub async fn run(config: Config, tls: Option<Tls>) -> anyhow::Result<()> {
    let App {
        http: http_state,
        session,
        frame_limits,
        quotas,
    } = build(&config)?;
    let budget_file = config.server.state_dir.join("budget.json");
    let persist_every = config.budget.persist_interval.0;
    let maintenance = quotas
        .clone()
        .maintain(Some(budget_file.clone()), persist_every);
    tokio::spawn(maintenance);
    start_healthcheck(&config.monitoring, http_state.ops.registry.clone());
    let origins = http_state.origins.clone();
    let app = http::router(http_state);
    let (rustls, identity) = tls.map(|t| (t.rustls, t.identity)).unzip();
    let wt_endpoint = match (config.transport.wt_mode, identity) {
        (WtMode::Off, _) | (_, None) => None,
        (WtMode::OptIn | WtMode::Auto, Some(identity)) => Some(wt_endpoint(&config, identity)?),
    };

    tracing::info!(
        ws = %config.server.ws_listen,
        wt = ?wt_endpoint.as_ref().map(|_| config.server.wt_listen),
        "relay listening"
    );
    let ws_server = serve_http(config.server.ws_listen, rustls, app);
    let wt_server = async {
        match wt_endpoint {
            Some(endpoint) => wt::serve(endpoint, session, frame_limits, Some(origins)).await,
            None => std::future::pending().await,
        }
    };
    tokio::select! {
        r = ws_server => r.context("websocket server")?,
        () = wt_server => {}
        r = stop_requested() => r?,
    }
    tracing::info!("shutting down");
    quotas.save(budget_file).await;
    Ok(())
}

fn start_healthcheck(monitoring: &Monitoring, registry: Registry) {
    // Validated with the config; empty means off.
    let Some(url) = healthcheck::ping_url(&monitoring.healthcheck_url) else {
        return;
    };
    let stuck_after = monitoring.stuck_after.0;
    let health = move || {
        let stuck = registry.stuck_rooms(stuck_after);
        (stuck > 0)
            .then(|| format!("{stuck} room(s) busy with one command for over {stuck_after:?}"))
    };
    tokio::spawn(healthcheck::run(
        url,
        monitoring.healthcheck_interval.0,
        health,
    ));
    tracing::info!("healthcheck pings on");
}

async fn serve_http(
    addr: SocketAddr,
    tls: Option<RustlsConfig>,
    app: Router,
) -> std::io::Result<()> {
    let service = app.into_make_service_with_connect_info::<SocketAddr>();
    match tls {
        Some(tls) => axum_server::bind_rustls(addr, tls).serve(service).await,
        None => axum_server::bind(addr).serve(service).await,
    }
}

/// Ctrl-C in a terminal, SIGTERM from systemd and Docker.
async fn stop_requested() -> anyhow::Result<()> {
    let mut terminate = signal(SignalKind::terminate()).context("SIGTERM handler")?;
    tokio::select! {
        r = tokio::signal::ctrl_c() => r.context("Ctrl-C handler"),
        _ = terminate.recv() => Ok(()),
    }
}

fn registry_config(config: &Config) -> anyhow::Result<RegistryConfig> {
    Ok(RegistryConfig {
        room_inbound: u32::try_from(config.capacity.per_room_inbound.0)?,
        room: RoomConfig {
            lag_timeout: config.capacity.lag_timeout.0,
            stall_timeout: config.capacity.stall_timeout.0,
            idle_ttl: config.room.idle_ttl.0,
            disconnect_grace: config.room.disconnect_grace.0,
            approval_timeout: config.room.approval_timeout.0,
            max_lifetime: config.room.max_room_lifetime.0,
            max_receivers: config.room.max_receivers,
            max_pake_failures: config.room.max_pake_failures,
            max_pairing_frames: config.room.max_pairing_frames,
            max_concurrent_senders: config.room.max_concurrent_senders,
            max_invites: config.room.max_invites,
            files: FileLimits {
                max_file_size: config.file.max_file_size.0,
                max_files: config.file.max_files_per_room,
                max_room_upload: config.file.max_room_upload.0,
                chunk_size_min: u32::try_from(config.frame.chunk_size_min.0)?,
                chunk_size_max: u32::try_from(config.frame.chunk_size_max.0)?,
            },
            max_room_egress: config.room.max_room_egress.0,
            max_room_control_egress: config.room.max_room_control_egress.0,
            retransmit_allowance: config.file.retransmit_allowance,
        },
        saver: SaverLimits {
            max_file_size: config.budget.saver_max_file_size.0,
            max_receivers: config.budget.saver_max_receivers,
            max_room_upload: config.budget.saver_max_room_upload.0,
        },
        max_rooms: usize::try_from(config.capacity.max_rooms)?,
        admission: Admission::Created,
    })
}

fn ipv6_blocks(ip: &PerIp) -> Ipv6Blocks {
    Ipv6Blocks {
        per_56: ip.ipv6_56_factor,
        per_48: ip.ipv6_48_factor,
    }
}

fn quotas(config: &Config) -> anyhow::Result<Quotas> {
    let ip = &config.per_ip;
    let per_ip = IpLimits {
        max_open_rooms: ip.max_open_rooms,
        daily_upload: ip.daily_upload.0,
        daily_egress: ip.daily_egress.0,
        room_create_rate: rate_policy(ip.room_create_rate),
        join_rate: rate_policy(ip.join_rate),
        ipv6_blocks: ipv6_blocks(ip),
        failed_lookup_rate: rate_policy(config.capacity.failed_lookup_rate),
    };
    let b = &config.budget;
    let budget = BudgetLimits {
        daily_egress: b.daily_egress.0,
        monthly_egress: b.monthly_egress.0,
        soft_threshold: b.soft_threshold,
        hard_threshold: b.hard_threshold,
        billing_cycle_day: i8::try_from(b.billing_cycle_day)?,
        timezone: jiff::tz::TimeZone::get(&b.timezone).context("budget.timezone")?,
    };
    Ok(Quotas {
        per_ip: Arc::new(QuotaManager::new(per_ip)),
        budget: Arc::new(BudgetManager::new(budget)),
        egress: Arc::new(EgressPacer::new(
            config.bandwidth.global_egress.bytes_per_sec(),
            config.bandwidth.room_egress_max.bytes_per_sec(),
        )),
        connections: Arc::new(ConnectionGate::new(
            config.capacity.max_connections,
            ip.max_connections,
            ipv6_blocks(ip),
        )),
        transfers: Arc::new(TransferCapacity::new(
            config.capacity.max_active_transfer_rooms,
            usize::try_from(config.capacity.global_buffer.0)?,
        )),
    })
}

fn rate_policy(rate: Rate) -> RatePolicy {
    RatePolicy {
        count: rate.count,
        per: rate.per,
    }
}

fn wt_endpoint(
    config: &Config,
    identity: wtransport::Identity,
) -> anyhow::Result<Endpoint<wtransport::endpoint::endpoint_side::Server>> {
    let quic = &config.transport.quic;
    let server_config = ServerConfig::builder()
        .with_bind_address(config.server.wt_listen)
        .with_identity(identity)
        .keep_alive_interval(Some(quic.keep_alive.0))
        .max_idle_timeout(Some(quic.max_idle_timeout.0))
        .context("transport.quic.max_idle_timeout")?
        .build();
    Endpoint::server(server_config).context("WebTransport listener")
}
