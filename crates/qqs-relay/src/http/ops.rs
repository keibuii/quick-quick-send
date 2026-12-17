//! `GET /healthz` (public) and `GET /metrics` (Prometheus, `server.metrics_allow` only).

use std::fmt::Write as _;
use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::{ConnectInfo, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};

use crate::config::IpNet;
use crate::room::Registry;
use crate::stats::Stats;

const PROMETHEUS_TEXT: &str = "text/plain; version=0.0.4";

#[derive(Debug, Clone)]
pub struct OpsState {
    pub registry: Registry,
    pub stats: Arc<Stats>,
    pub metrics_allow: Arc<[IpNet]>,
}

pub async fn healthz() -> &'static str {
    "ok"
}

/// Answers 404 outside `metrics_allow`, so the endpoint is not advertised.
pub async fn metrics(
    State(state): State<OpsState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
) -> Response {
    if !state
        .metrics_allow
        .iter()
        .any(|net| net.contains(peer.ip()))
    {
        return StatusCode::NOT_FOUND.into_response();
    }
    let totals = state.stats.totals();
    let mut body = String::new();
    let rooms = state.registry.len() as u64;
    for (name, kind, help, value) in [
        ("qqs_rooms", "gauge", "Open rooms.", rooms),
        (
            "qqs_bytes_in_total",
            "counter",
            "Bytes received from clients.",
            totals.bytes_in,
        ),
        (
            "qqs_bytes_out_total",
            "counter",
            "Bytes queued to clients.",
            totals.bytes_out,
        ),
        (
            "qqs_bytes_skipped_total",
            "counter",
            "Broadcast bytes not sent to lagging receivers.",
            totals.bytes_skipped,
        ),
    ] {
        // Writing to a String cannot fail.
        let _ = write!(
            body,
            "# HELP {name} {help}\n# TYPE {name} {kind}\n{name} {value}\n"
        );
    }
    ([(header::CONTENT_TYPE, PROMETHEUS_TEXT)], body).into_response()
}
