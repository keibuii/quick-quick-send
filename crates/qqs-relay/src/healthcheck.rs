//! Pings a healthchecks.io-style URL while the relay runs. The check alerts
//! its owner when the pings stop, so it also notices the whole machine going
//! down (docs/design/08-deployment.md, monitoring).
//!
//! Before each ping it asks `health` what is wrong, if anything: then it pings
//! `<url>/fail` with that reason, which alerts at once.
//!
//! Runs as its own task: a slow or failing ping never touches the rooms.

use std::sync::Arc;
use std::time::Duration;

use http_body_util::Full;
use hyper::body::Bytes;
use hyper::{Method, Request, Uri};
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use tokio::time::{MissedTickBehavior, interval, timeout};

/// One ping may take this long before it counts as failed.
const PING_TIMEOUT: Duration = Duration::from_secs(10);

type HttpClient = Client<HttpsConnector<HttpConnector>, Full<Bytes>>;

#[derive(Debug, thiserror::Error)]
pub enum PingError {
    #[error("no answer within {PING_TIMEOUT:?}")]
    Timeout,
    #[error("request failed: {0}")]
    Request(#[from] hyper_util::client::legacy::Error),
    #[error("answered {0}")]
    Status(hyper::StatusCode),
    #[error("cannot build the request: {0}")]
    Build(#[from] hyper::http::Error),
}

/// `url` as a ping target: an absolute http(s) URL with a host.
pub fn ping_url(url: &str) -> Option<Uri> {
    let uri: Uri = url.parse().ok()?;
    let web = matches!(uri.scheme_str(), Some("http" | "https"));
    (web && uri.host().is_some()).then_some(uri)
}

/// Pings `url` every `every`, until the relay stops. `health` returns why
/// the relay is unwell, or `None` when it is fine.
pub async fn run(url: Uri, every: Duration, health: impl Fn() -> Option<String>) {
    let client = match client() {
        Ok(client) => client,
        Err(error) => {
            tracing::error!(%error, "healthcheck pings off: no CA certificates");
            return;
        }
    };
    let fail = fail_url(&url);
    let mut tick = interval(every);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        let (target, reason) = match health() {
            None => (&url, String::new()),
            Some(reason) => {
                tracing::error!(%reason, "relay unhealthy");
                (&fail, reason)
            }
        };
        // The URL is a secret: it is not logged.
        if let Err(error) = ping(&client, target, reason).await {
            tracing::warn!(%error, "healthcheck ping failed");
        }
    }
}

/// healthchecks.io's failure signal: `/fail` after the ping path.
fn fail_url(url: &Uri) -> Uri {
    let path = url.path().trim_end_matches('/');
    let path_and_query = match url.query() {
        Some(query) => format!("{path}/fail?{query}"),
        None => format!("{path}/fail"),
    };
    let mut parts = url.clone().into_parts();
    parts.path_and_query = path_and_query.parse().ok();
    Uri::from_parts(parts).unwrap_or_else(|_| url.clone())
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

/// POST, so `reason` shows in the check's event log.
async fn ping(client: &HttpClient, url: &Uri, reason: String) -> Result<(), PingError> {
    let request = Request::builder()
        .method(Method::POST)
        .uri(url.clone())
        .body(Full::new(Bytes::from(reason)))?;
    let response = timeout(PING_TIMEOUT, client.request(request))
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
    use std::sync::Mutex;

    use axum::Router;
    use axum::http::StatusCode;
    use axum::routing::post;

    use super::*;

    /// A ping endpoint answering `status`, and the paths and bodies it got.
    async fn endpoint(status: StatusCode) -> (Uri, Arc<Mutex<Vec<(String, String)>>>) {
        let pings = Arc::new(Mutex::new(Vec::new()));
        let seen = pings.clone();
        let app = Router::new().fallback(post(move |uri: axum::http::Uri, body: String| {
            seen.lock()
                .expect("pings")
                .push((uri.path().to_owned(), body));
            async move { status }
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move { axum::serve(listener, app).await });
        let url = ping_url(&format!("http://{addr}/ping/abc")).expect("url");
        (url, pings)
    }

    /// Runs the pinger until `endpoint` got `count` pings.
    async fn pings(
        url: Uri,
        health: impl Fn() -> Option<String> + Send + 'static,
        count: usize,
        got: &Mutex<Vec<(String, String)>>,
    ) {
        let pinger = tokio::spawn(run(url, Duration::from_millis(20), health));
        let enough = async {
            while got.lock().expect("pings").len() < count {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        let result = timeout(Duration::from_secs(10), enough).await;
        pinger.abort();
        assert!(result.is_ok(), "{:?}", got.lock().expect("pings"));
    }

    #[tokio::test]
    async fn pings_keep_coming_while_the_relay_is_healthy() {
        let (url, got) = endpoint(StatusCode::OK).await;
        pings(url, || None, 3, &got).await;
        let got = got.lock().expect("pings");
        assert!(
            got.iter()
                .all(|(path, body)| path == "/ping/abc" && body.is_empty()),
            "{got:?}"
        );
    }

    #[tokio::test]
    async fn an_unhealthy_relay_pings_fail_with_the_reason() {
        let (url, got) = endpoint(StatusCode::OK).await;
        pings(url, || Some("1 room stuck".into()), 1, &got).await;
        let got = got.lock().expect("pings");
        assert_eq!(
            got[0],
            ("/ping/abc/fail".to_owned(), "1 room stuck".to_owned())
        );
    }

    #[test]
    fn the_fail_url_keeps_the_query() {
        let url = ping_url("https://hc-ping.com/key/slug/?create=1").expect("url");
        assert_eq!(
            fail_url(&url).to_string(),
            "https://hc-ping.com/key/slug/fail?create=1"
        );
    }

    #[tokio::test]
    async fn a_refused_ping_is_an_error() {
        let (url, got) = endpoint(StatusCode::NOT_FOUND).await;
        let error = ping(&client().expect("client"), &url, String::new())
            .await
            .expect_err("404");
        assert!(
            matches!(error, PingError::Status(StatusCode::NOT_FOUND)),
            "{error}"
        );
        assert_eq!(got.lock().expect("pings").len(), 1);
    }

    #[tokio::test]
    async fn an_unreachable_endpoint_is_an_error() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        drop(listener);
        let url = ping_url(&format!("http://{addr}/ping/abc")).expect("url");
        let error = ping(&client().expect("client"), &url, String::new())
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
