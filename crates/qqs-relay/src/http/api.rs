//! `GET /api/v1/limits` and `POST /api/v1/rooms` (docs/design/09-api-and-data-flow.md §2).

use std::net::SocketAddr;
use std::time::Duration;

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{ConnectInfo, State};
use axum::http::StatusCode;
use qqs_protocol::{BudgetMode, ErrorCode, Limits, PROTOCOL_VERSION, SendPolicy};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::error::ApiError;
use crate::config::{Config, WtMode};
use crate::quota::{IpPrefix, OpenRoom, Quotas};
use crate::room::{CreateError, Registry, RoomSettings};

/// Suggested wait when the relay has no room left.
const HTTPS_PORT: u16 = 443;

#[derive(Debug, Clone)]
pub struct ApiState {
    pub registry: Registry,
    pub quotas: Quotas,
    pub default_send_policy: SendPolicy,
    pub idle_ttl: Duration,
    pub wt_mode: WtMode,
    pub endpoints: Endpoints,
}

impl ApiState {
    #[must_use]
    pub fn new(config: &Config, registry: Registry, quotas: Quotas) -> Self {
        Self {
            registry,
            quotas,
            default_send_policy: config.room.default_send_policy,
            idle_ttl: config.room.idle_ttl.0,
            wt_mode: config.transport.wt_mode,
            endpoints: Endpoints::new(config),
        }
    }
}

/// Where clients connect for realtime traffic.
#[derive(Debug, Clone, Serialize)]
pub struct Endpoints {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wt: Option<String>,
    pub ws: String,
}

impl Endpoints {
    fn new(config: &Config) -> Self {
        let host = &config.server.public_host;
        let wt = (config.transport.wt_mode != WtMode::Off)
            .then(|| url("https", host, config.server.wt_listen.port(), "/v1/wt"));
        let ws_port = if config.server.tls {
            config.server.ws_listen.port()
        } else {
            HTTPS_PORT // the proxy's, not ours
        };
        let ws = url("wss", host, ws_port, "/v1/ws");
        Self { wt, ws }
    }
}

fn url(scheme: &str, host: &str, port: u16, path: &str) -> String {
    if port == HTTPS_PORT {
        format!("{scheme}://{host}{path}")
    } else {
        format!("{scheme}://{host}:{port}{path}")
    }
}

#[derive(Debug, Serialize)]
pub struct LimitsResponse {
    #[serde(flatten)]
    limits: Limits,
    protocol_versions: [u8; 1],
}

pub async fn limits(State(state): State<ApiState>) -> Json<LimitsResponse> {
    Json(LimitsResponse {
        limits: state.registry.limits(state.quotas.budget.mode()),
        protocol_versions: [PROTOCOL_VERSION],
    })
}

#[derive(Debug, Deserialize)]
pub struct CreateRoomRequest {
    #[serde(default)]
    send_policy: Option<SendPolicy>,
    #[serde(default = "default_shared_code")]
    shared_code: bool,
}

fn default_shared_code() -> bool {
    true
}

#[derive(Serialize)]
pub struct CreateRoomResponse {
    room_code: String,
    host_token: String,
    expires_at: String,
    endpoints: Endpoints,
    wt_mode: WtMode,
    send_policy: SendPolicy,
    limits: Limits,
}

/// Leaves out the code and the token, which must never reach a log line.
impl std::fmt::Debug for CreateRoomResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CreateRoomResponse")
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

pub async fn create_room(
    State(state): State<ApiState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    body: Result<Json<CreateRoomRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<CreateRoomResponse>), ApiError> {
    let Json(request) = body.map_err(|e| ApiError::bad_request(e.body_text()))?;
    let send_policy = request.send_policy.unwrap_or(state.default_send_policy);
    if send_policy == SendPolicy::Mesh {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            ErrorCode::PolicyNotSupported,
            "send_policy \"mesh\" is not supported yet",
        ));
    }
    let settings = RoomSettings {
        send_policy,
        shared_code: request.shared_code,
    };
    let (mode, open_room) = admit(&state, IpPrefix::from(peer.ip()))?;
    let room = state
        .registry
        .create(settings, mode, open_room)
        .map_err(create_error)?;
    let response = CreateRoomResponse {
        room_code: room.code,
        host_token: room.host_token.encode(),
        expires_at: rfc3339_after(state.idle_ttl)?,
        endpoints: state.endpoints,
        wt_mode: state.wt_mode,
        send_policy,
        limits: state.registry.limits(mode),
    };
    Ok((StatusCode::CREATED, Json(response)))
}

/// Rate limit, budget, then the creator's open-room slot, which is held
/// until the room closes.
fn admit(state: &ApiState, client: IpPrefix) -> Result<(BudgetMode, OpenRoom), ApiError> {
    let now = std::time::Instant::now();
    state.quotas.per_ip.check_create_rate(client, now)?;
    let mode = state.quotas.budget.admit_room(jiff::Timestamp::now())?;
    let open_room = state.quotas.per_ip.open_room(client, now)?;
    Ok((mode, open_room))
}

fn create_error(e: CreateError) -> ApiError {
    match e {
        CreateError::Full => ApiError::server_busy("Too many open rooms"),
        CreateError::Random(err) => {
            tracing::error!(%err, "cannot create room");
            internal_error()
        }
    }
}

fn internal_error() -> ApiError {
    ApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        ErrorCode::ServerBusy,
        "Internal error",
    )
}

/// `now + after` in UTC, whole seconds: `2026-12-17T10:15:00Z`.
fn rfc3339_after(after: Duration) -> Result<String, ApiError> {
    (OffsetDateTime::now_utc() + after)
        .replace_nanosecond(0)
        .ok()
        .and_then(|t| t.format(&Rfc3339).ok())
        .ok_or_else(internal_error)
}
