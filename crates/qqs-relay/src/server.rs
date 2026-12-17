//! Production entry point: everything comes from `relay.toml`.

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::Context;
use qqs_protocol::{BudgetMode, FrameLimits, Limits};
use wtransport::{Endpoint, ServerConfig};

use crate::config::{Config, WtMode};
use crate::http::{self, ApiState, HttpState, OpsState};
use crate::origin::OriginPolicy;
use crate::room::{Admission, FileLimits, Registry, RegistryConfig, RoomConfig};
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
}

pub fn build(config: &Config) -> anyhow::Result<App> {
    let stats = Arc::new(Stats::default());
    let registry = Registry::new(registry_config(config)?, stats.clone());
    let limits = limits(config)?;
    let frame_limits = FrameLimits::new(
        limits.chunk_size,
        u32::try_from(config.frame.control_frame_max.0)?,
    );
    let session = SessionConfig {
        registry: registry.clone(),
        stats: stats.clone(),
        per_receiver_queue: usize::try_from(config.capacity.per_receiver_queue.0)?,
        limits: limits.clone(),
    };
    let http = HttpState {
        api: ApiState::new(config, registry.clone(), limits),
        ops: OpsState {
            registry,
            stats,
            metrics_allow: config.server.metrics_allow.clone().into(),
        },
        ws: WsState {
            session: session.clone(),
            frame_limits,
        },
        origins: OriginPolicy::new(&config.server.allowed_origins),
    };
    Ok(App {
        http,
        session,
        frame_limits,
    })
}

pub async fn run(config: Config, tls: Tls) -> anyhow::Result<()> {
    let App {
        http: http_state,
        session,
        frame_limits,
    } = build(&config)?;
    let origins = http_state.origins.clone();
    let app = http::router(http_state);
    let wt_endpoint = match config.transport.wt_mode {
        WtMode::Off => None,
        WtMode::OptIn | WtMode::Auto => Some(wt_endpoint(&config, tls.identity)?),
    };

    tracing::info!(
        ws = %config.server.ws_listen,
        wt = ?wt_endpoint.as_ref().map(|_| config.server.wt_listen),
        "relay listening"
    );
    let ws_server = axum_server::bind_rustls(config.server.ws_listen, tls.rustls)
        .serve(app.into_make_service_with_connect_info::<SocketAddr>());
    let wt_server = async {
        match wt_endpoint {
            Some(endpoint) => wt::serve(endpoint, session, frame_limits, Some(origins)).await,
            None => std::future::pending().await,
        }
    };
    tokio::select! {
        r = ws_server => r.context("websocket server")?,
        () = wt_server => {}
        _ = tokio::signal::ctrl_c() => tracing::info!("shutting down"),
    }
    Ok(())
}

fn registry_config(config: &Config) -> anyhow::Result<RegistryConfig> {
    Ok(RegistryConfig {
        room: RoomConfig {
            lag_timeout: config.capacity.lag_timeout.0,
            disconnect_grace: config.room.disconnect_grace.0,
            max_lifetime: config.room.max_room_lifetime.0,
            max_receivers: config.room.max_receivers,
            max_pake_failures: config.room.max_pake_failures,
            max_concurrent_senders: config.room.max_concurrent_senders,
            max_invites: config.room.max_invites,
            files: FileLimits {
                max_file_size: config.file.max_file_size.0,
                max_files: config.file.max_files_per_room,
                max_room_upload: config.file.max_room_upload.0,
                chunk_size_min: u32::try_from(config.frame.chunk_size_min.0)?,
                chunk_size_max: u32::try_from(config.frame.chunk_size_max.0)?,
            },
        },
        max_rooms: usize::try_from(config.capacity.max_rooms)?,
        idle_ttl: config.room.idle_ttl.0,
        admission: Admission::Created,
    })
}

/// Limits announced to clients. Budget modes arrive with `BudgetManager`.
fn limits(config: &Config) -> anyhow::Result<Limits> {
    Ok(Limits {
        mode: BudgetMode::Normal,
        max_file_size: config.file.max_file_size.0,
        max_files_per_room: config.file.max_files_per_room,
        max_room_upload: config.file.max_room_upload.0,
        max_receivers: config.room.max_receivers,
        chunk_size: u32::try_from(config.frame.chunk_size_max.0)?,
    })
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
