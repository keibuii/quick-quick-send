//! QuickQuickSend relay.
//!
//! `qqs-relay --config relay.toml` runs the relay from its config file (plus
//! `QQS_<SECTION>__<KEY>` overrides). `--config` can be repeated: later files
//! override single keys of earlier ones. Without `--config` it runs the
//! benchmark build used by `deploy/bench` (see [`bench`]).
#![forbid(unsafe_code)]

mod bench;
mod config;
#[cfg(test)]
mod e2e;
mod healthcheck;
mod http;
mod origin;
mod outbound;
mod quota;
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
#[command(version, about = "QuickQuickSend relay")]
struct Args {
    /// `relay.toml`; repeat it to override keys of one file with another.
    /// Without it the relay runs as a benchmark build.
    #[arg(long, env = "QQS_CONFIG")]
    config: Vec<PathBuf>,
    /// Only report whether the config is valid.
    #[arg(long, requires = "config")]
    check_config: bool,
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
    if args.config.is_empty() {
        return runtime(None)?.block_on(bench::run(args.bench));
    }
    let config = config::Config::load(&args.config, std::env::vars())?;
    tracing::info!(files = ?args.config, "config loaded");
    if args.check_config {
        return Ok(());
    }
    runtime(Some(config.runtime.worker_threads))?.block_on(async {
        let server = &config.server;
        let tls = if args.dev_self_signed {
            let names = [server.public_host.clone(), "localhost".into()];
            Some(tls::Tls::self_signed(&names).await?)
        } else if server.tls {
            Some(tls::Tls::from_pem_files(&server.tls_cert, &server.tls_key).await?)
        } else {
            None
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
