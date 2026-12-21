//! The HTTPS surface on the TCP listener: REST API, WebSocket upgrade and
//! operational endpoints (docs/design/09-api-and-data-flow.md §1).

mod api;
mod client_addr;
mod error;
mod ops;
mod origin;
mod seat;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::middleware::from_fn_with_state;
use axum::routing::{get, post};

pub use api::ApiState;
pub use error::ApiError;
pub use ops::OpsState;

use crate::config::IpNet;
use crate::origin::OriginPolicy;
use crate::ws::{self, WsState};

/// REST bodies are tiny JSON objects; anything larger is not ours.
const MAX_REST_BODY: usize = 4 * 1024;

#[derive(Debug, Clone)]
pub struct HttpState {
    pub api: ApiState,
    pub ops: OpsState,
    pub ws: WsState,
    pub origins: OriginPolicy,
    pub trusted_proxies: Arc<[IpNet]>,
}

pub fn router(state: HttpState) -> Router {
    let rest = Router::new()
        .route("/api/v1/limits", get(api::limits))
        .route("/api/v1/rooms", post(api::create_room))
        .route("/api/v1/rooms/{code}/seat", post(seat::check))
        .with_state(state.api)
        .layer(DefaultBodyLimit::max(MAX_REST_BODY))
        .layer(from_fn_with_state(state.origins.clone(), origin::cors));
    let realtime = Router::new()
        .route("/v1/ws", get(ws::upgrade))
        .with_state(state.ws)
        .layer(from_fn_with_state(state.origins, origin::require));
    let ops = Router::new()
        .route("/healthz", get(ops::healthz))
        .route("/metrics", get(ops::metrics))
        .with_state(state.ops);
    // Ops routes see the socket's own address: `metrics_allow` must not be
    // passed by an address a proxy merely forwards.
    rest.merge(realtime)
        .layer(from_fn_with_state(
            state.trusted_proxies,
            client_addr::resolve,
        ))
        .merge(ops)
}
