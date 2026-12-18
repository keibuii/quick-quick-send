//! `POST /api/v1/rooms` against a relay started with `--config`: a bare
//! HTTP/1.1 request, so the load generator needs no HTTP client crate.

use std::sync::Arc;

use anyhow::{Context, bail};
use rustls::pki_types::ServerName;
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

use crate::client::{Target, insecure_tls};

/// A room created over REST.
#[derive(Debug, Clone)]
pub struct CreatedRoom {
    pub room_code: String,
    pub host_token: String,
}

/// Creates a room on the relay's TCP listener (the WebSocket address).
pub async fn create_room(target: &Target) -> anyhow::Result<CreatedRoom> {
    let (status, body) = post(target, "/api/v1/rooms", "{}").await?;
    if status != 201 {
        bail!("POST /api/v1/rooms answered {status}: {body}");
    }
    let json: Value = serde_json::from_str(&body).context("room JSON")?;
    let field = |name: &str| {
        json[name]
            .as_str()
            .map(str::to_owned)
            .with_context(|| format!("no {name} in the room JSON"))
    };
    Ok(CreatedRoom {
        room_code: field("room_code")?,
        host_token: field("host_token")?,
    })
}

/// Sends one JSON POST; returns the status and the body.
pub async fn post(target: &Target, path: &str, json: &str) -> anyhow::Result<(u16, String)> {
    let origin = target
        .origin
        .as_deref()
        .map(|o| format!("Origin: {o}\r\n"))
        .unwrap_or_default();
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: {}\r\n{origin}Content-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{json}",
        target.addr,
        json.len()
    );
    let tcp = TcpStream::connect(&target.addr).await?;
    let response = if target.tls {
        let connector = TlsConnector::from(Arc::new(insecure_tls()?));
        let host = target
            .addr
            .rsplit_once(':')
            .map_or(&*target.addr, |(h, _)| h);
        let name = ServerName::try_from(host.to_owned())?;
        exchange(connector.connect(name, tcp).await?, &request).await?
    } else {
        exchange(tcp, &request).await?
    };
    parse_response(&response)
}

async fn exchange<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    request: &str,
) -> anyhow::Result<String> {
    stream.write_all(request.as_bytes()).await?;
    let mut response = Vec::new();
    // A TLS peer may close without close_notify; what was read still counts.
    let _ = stream.read_to_end(&mut response).await;
    Ok(String::from_utf8_lossy(&response).into_owned())
}

fn parse_response(response: &str) -> anyhow::Result<(u16, String)> {
    let (head, body) = response
        .split_once("\r\n\r\n")
        .context("no HTTP header end")?;
    let status = head
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .context("no HTTP status")?;
    Ok((status, body.to_owned()))
}
