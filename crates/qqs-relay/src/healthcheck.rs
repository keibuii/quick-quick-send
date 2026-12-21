//! Pings a healthchecks.io-style URL while the relay runs. The check alerts
//! its owner when the pings stop, so it also notices the whole machine going
//! down (docs/design/08-deployment.md, monitoring).
//!
//! Runs as its own task: a slow or failing ping never touches the rooms.

use std::sync::Arc;
use std::time::Duration;

use http_body_util::Empty;
use hyper::Uri;
use hyper::body::Bytes;
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use tokio::time::{MissedTickBehavior, interval, timeout};

/// One ping may take this long before it counts as failed.
const PING_TIMEOUT: Duration = Duration::from_secs(10);

type HttpClient = Client<HttpsConnector<HttpConnector>, Empty<Bytes>>;

#[derive(Debug, thiserror::Error)]
pub enum PingError {
    #[error("no answer within {PING_TIMEOUT:?}")]
    Timeout,
    #[error("request failed: {0}")]
    Request(#[from] hyper_util::client::legacy::Error),
    #[error("answered {0}")]
    Status(hyper::StatusCode),
}

/// `url` as a ping target: an absolute http(s) URL with a host.
pub fn ping_url(url: &str) -> Option<Uri> {
    let uri: Uri = url.parse().ok()?;
    let web = matches!(uri.scheme_str(), Some("http" | "https"));
    (web && uri.host().is_some()).then_some(uri)
}

/// Pings `url` every `every`, until the relay stops.
pub async fn run(url: Uri, every: Duration) {
    let client = match client() {
        Ok(client) => client,
        Err(error) => {
            tracing::error!(%error, "healthcheck pings off: no CA certificates");
            return;
        }
    };
    let mut tick = interval(every);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        // The URL is a secret: it is not logged.
        if let Err(error) = ping(&client, &url).await {
            tracing::warn!(%error, "healthcheck ping failed");
        }
    }
}

fn client() -> std::io::Result<HttpClient> {
    // Both rustls providers are compiled in (via wtransport), so it cannot
    // pick one by itself.
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let https = HttpsConnectorBuilder::new()
        .with_provider_and_native_roots(provider)?
        .https_or_http()
        .enable_http1()
        .build();
    Ok(Client::builder(TokioExecutor::new()).build(https))
}

async fn ping(client: &HttpClient, url: &Uri) -> Result<(), PingError> {
    let response = timeout(PING_TIMEOUT, client.get(url.clone()))
        .await
        .map_err(|_| PingError::Timeout)??;
    let status = response.status();
    if status.is_success() {
        Ok(())
    } else {
        Err(PingError::Status(status))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use axum::Router;
    use axum::http::StatusCode;
    use axum::routing::get;

    use super::*;

    /// A ping endpoint answering `status`, and how many pings it got.
    async fn endpoint(status: StatusCode) -> (Uri, Arc<AtomicUsize>) {
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = hits.clone();
        let app = Router::new().route(
            "/ping/{uuid}",
            get(move || {
                counter.fetch_add(1, Ordering::SeqCst);
                async move { status }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move { axum::serve(listener, app).await });
        let url = ping_url(&format!("http://{addr}/ping/abc")).expect("url");
        (url, hits)
    }

    #[tokio::test]
    async fn pings_keep_coming_while_the_relay_runs() {
        let (url, hits) = endpoint(StatusCode::OK).await;
        let pinger = tokio::spawn(run(url, Duration::from_millis(20)));
        let three_pings = async {
            while hits.load(Ordering::SeqCst) < 3 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        let result = timeout(Duration::from_secs(10), three_pings).await;
        pinger.abort();
        assert!(result.is_ok(), "{hits:?}");
    }

    #[tokio::test]
    async fn a_refused_ping_is_an_error() {
        let (url, hits) = endpoint(StatusCode::NOT_FOUND).await;
        let error = ping(&client().expect("client"), &url)
            .await
            .expect_err("404");
        assert!(
            matches!(error, PingError::Status(StatusCode::NOT_FOUND)),
            "{error}"
        );
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn an_unreachable_endpoint_is_an_error() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        drop(listener);
        let url = ping_url(&format!("http://{addr}/ping/abc")).expect("url");
        let error = ping(&client().expect("client"), &url)
            .await
            .expect_err("nothing listens");
        assert!(matches!(error, PingError::Request(_)), "{error}");
    }

    #[test]
    fn only_absolute_web_urls_are_ping_targets() {
        assert!(ping_url("https://hc-ping.com/1f2e").is_some());
        assert!(ping_url("http://10.0.0.5:8000/ping/1f2e").is_some());
        for bad in [
            "",
            "hc-ping.com/1f2e",
            "/ping/1f2e",
            "ftp://hc-ping.com/1f2e",
        ] {
            assert!(ping_url(bad).is_none(), "{bad}");
        }
    }
}
