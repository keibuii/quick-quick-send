//! QuicQuicSend relay.
//!
//! `qqs-relay --config relay.toml` runs the relay from its config file (plus
//! `QQS_<SECTION>__<KEY>` overrides). Without `--config` it runs the
//! benchmark build used by `deploy/bench` (see [`bench`]).
//!
//! Not yet enforced: pairing approval, quota, egress budget and `send_policy`.
#![forbid(unsafe_code)]

mod bench;
#[expect(
    dead_code,
    reason = "quota, budget, invites and QUIC windows read the rest of the config in later Phase 1 steps"
)]
mod config;
mod http;
mod origin;
mod outbound;
mod room;
mod server;
mod session;
mod stats;
mod tls;
mod ws;
mod wt;

use std::path::PathBuf;

use anyhow::Context;
use clap::Parser;

#[derive(Debug, Parser)]
#[command(version, about = "QuicQuicSend relay")]
struct Args {
    /// `relay.toml`. Without it the relay runs as a benchmark build.
    #[arg(long, env = "QQS_CONFIG")]
    config: Option<PathBuf>,
    /// With `--config`: use a self-signed certificate for `server.public_host`
    /// and localhost instead of `server.tls_cert` / `server.tls_key`.
    /// For local development only.
    #[arg(long, requires = "config")]
    dev_self_signed: bool,
    #[command(flatten)]
    bench: bench::BenchArgs,
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let args = Args::parse();
    let Some(path) = args.config else {
        return runtime(None)?.block_on(bench::run(args.bench));
    };
    let config = config::Config::load(&path, std::env::vars())
        .with_context(|| format!("loading {}", path.display()))?;
    tracing::info!(config = %path.display(), "config loaded");
    runtime(Some(config.runtime.worker_threads))?.block_on(async {
        let tls = if args.dev_self_signed {
            let names = [config.server.public_host.clone(), "localhost".into()];
            tls::Tls::self_signed(&names).await?
        } else {
            tls::Tls::from_pem_files(&config.server.tls_cert, &config.server.tls_key).await?
        };
        server::run(config, tls).await
    })
}

/// A multi-threaded runtime; `None` lets tokio use one worker per core.
fn runtime(worker_threads: Option<usize>) -> anyhow::Result<tokio::runtime::Runtime> {
    let mut builder = tokio::runtime::Builder::new_multi_thread();
    if let Some(n) = worker_threads {
        builder.worker_threads(n);
    }
    builder.enable_all().build().context("tokio runtime")
}
