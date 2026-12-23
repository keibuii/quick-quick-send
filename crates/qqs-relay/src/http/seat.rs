//! `POST /api/v1/rooms/{code}/seat` (docs/design/09-api-and-data-flow.md §2):
//! lets an app that was closed tell whether it can still go back to its room,
//! without going back.

use std::net::SocketAddr;

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{ConnectInfo, Path, State};
use serde::{Deserialize, Serialize};

use super::api::ApiState;
use super::error::ApiError;
use crate::quota::IpPrefix;
use crate::room::SeatState;

#[derive(Deserialize)]
pub struct SeatRequest {
    session_token: String,
}

#[derive(Debug, Serialize)]
pub struct SeatResponse {
    seat: SeatState,
}

/// Counts as a join, and as a failed lookup if there is no such room: like a
/// join, it tells whether a room exists.
pub async fn check(
    State(state): State<ApiState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path(code): Path<String>,
    body: Result<Json<SeatRequest>, JsonRejection>,
) -> Result<Json<SeatResponse>, ApiError> {
    let Json(request) = body.map_err(|e| ApiError::bad_request(e.body_text()))?;
    let client = IpPrefix::from(peer.ip());
    let now = std::time::Instant::now();
    let quota = &state.quotas.per_ip;
    quota.check_join_rate(client, now)?;
    quota.check_lookups(now)?;
    let seat = state.registry.seat(&code, request.session_token).await;
    if seat == SeatState::Closed {
        quota.lookup_failed(now);
    }
    Ok(Json(SeatResponse { seat }))
}
