//! `GET /healthz` (public) and `GET /metrics` (Prometheus, `server.metrics_allow` only).

use std::fmt::Write as _;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{ConnectInfo, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};

use qqs_protocol::BudgetMode;

use crate::config::IpNet;
use crate::quota::{BudgetManager, ConnectionGate, TransferCapacity};
use crate::room::Registry;
use crate::stats::Stats;

const PROMETHEUS_TEXT: &str = "text/plain; version=0.0.4";

#[derive(Debug, Clone)]
pub struct OpsState {
    pub registry: Registry,
    pub stats: Arc<Stats>,
    pub budget: Arc<BudgetManager>,
    pub connections: Arc<ConnectionGate>,
    pub transfers: Arc<TransferCapacity>,
    pub metrics_allow: Arc<[IpNet]>,
    /// For `qqs_rooms_stuck`.
    pub stuck_after: Duration,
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
    let mut body = String::new();
    for (name, kind, help, value) in samples(&state) {
        // Writing to a String cannot fail.
        let _ = write!(
            body,
            "# HELP {name} {help}\n# TYPE {name} {kind}\n{name} {value}\n"
        );
    }
    ([(header::CONTENT_TYPE, PROMETHEUS_TEXT)], body).into_response()
}

type Sample = (&'static str, &'static str, &'static str, u64);

fn samples(state: &OpsState) -> Vec<Sample> {
    let mut samples = traffic_samples(state).to_vec();
    samples.extend(capacity_samples(state));
    samples.extend(budget_samples(state));
    samples
}

fn traffic_samples(state: &OpsState) -> [Sample; 6] {
    let totals = state.stats.totals();
    let rooms = state.registry.len() as u64;
    let stuck = state.registry.stuck_rooms(state.stuck_after) as u64;
    let connections = u64::from(state.connections.open());
    [
        ("qqs_rooms", "gauge", "Open rooms.", rooms),
        (
            "qqs_rooms_stuck",
            "gauge",
            "Rooms busy with one command for over monitoring.stuck_after.",
            stuck,
        ),
        (
            "qqs_connections",
            "gauge",
            "Open WS and WT connections.",
            connections,
        ),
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
    ]
}

fn capacity_samples(state: &OpsState) -> [Sample; 2] {
    let transfers = &state.transfers;
    [
        (
            "qqs_transfer_rooms",
            "gauge",
            "Rooms with a file being sent.",
            u64::from(transfers.active_rooms()),
        ),
        (
            "qqs_buffered_bytes",
            "gauge",
            "Data bytes queued to clients.",
            transfers.buffered_bytes() as u64,
        ),
    ]
}

fn budget_samples(state: &OpsState) -> [Sample; 5] {
    let (daily, monthly) = state.budget.used();
    let (daily_limit, monthly_limit) = state.budget.limits();
    let mode = match state.budget.mode() {
        BudgetMode::Normal => 0,
        BudgetMode::Saver => 1,
        BudgetMode::Paused => 2,
    };
    [
        (
            "qqs_budget_daily_egress_bytes",
            "gauge",
            "Egress counted today.",
            daily,
        ),
        (
            "qqs_budget_monthly_egress_bytes",
            "gauge",
            "Egress counted this cycle.",
            monthly,
        ),
        (
            "qqs_budget_daily_limit_bytes",
            "gauge",
            "Egress allowed per day.",
            daily_limit,
        ),
        (
            "qqs_budget_monthly_limit_bytes",
            "gauge",
            "Egress allowed per cycle.",
            monthly_limit,
        ),
        (
            "qqs_budget_mode",
            "gauge",
            "0 normal, 1 saver, 2 paused.",
            mode,
        ),
    ]
}
