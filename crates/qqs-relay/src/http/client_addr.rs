//! Finds the real client behind a reverse proxy.
//!
//! Quotas and `/metrics` work per client network. Behind a proxy every request
//! comes from the proxy's address, so the address it reports is used instead,
//! but only when the request really comes from `server.trusted_proxies`:
//! anyone can send an `X-Forwarded-For` header.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, HeaderName};
use axum::middleware::Next;
use axum::response::Response;

use crate::config::IpNet;

const FORWARDED_FOR: HeaderName = HeaderName::from_static("x-forwarded-for");

/// Replaces `ConnectInfo`, so handlers need not know whether there is a proxy.
pub async fn resolve(
    State(proxies): State<Arc<[IpNet]>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    mut request: Request,
    next: Next,
) -> Response {
    let client = client_ip(peer.ip(), request.headers(), &proxies);
    let client = SocketAddr::new(client, peer.port());
    request.extensions_mut().insert(ConnectInfo(client));
    next.run(request).await
}

/// Each proxy appends the address it saw, so the list is only trustworthy
/// from the right: the client is the first address that is not a proxy.
fn client_ip(peer: IpAddr, headers: &HeaderMap, proxies: &[IpNet]) -> IpAddr {
    let trusted = |ip: IpAddr| proxies.iter().any(|net| net.contains(ip));
    let mut client = peer;
    for hop in forwarded_for(headers).into_iter().rev() {
        if !trusted(client) {
            break;
        }
        let Ok(ip) = hop.parse() else { break };
        client = ip;
    }
    client
}

fn forwarded_for(headers: &HeaderMap) -> Vec<&str> {
    headers
        .get_all(FORWARDED_FOR)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolved(peer: &str, forwarded: &[&str]) -> String {
        let proxies: Vec<IpNet> = ["172.16.0.0/12", "198.51.100.0/24"]
            .iter()
            .map(|net| net.parse().expect("network"))
            .collect();
        let mut headers = HeaderMap::new();
        for value in forwarded {
            headers.append(FORWARDED_FOR, value.parse().expect("header"));
        }
        client_ip(peer.parse().expect("ip"), &headers, &proxies).to_string()
    }

    #[test]
    fn uses_the_address_a_trusted_proxy_reports() {
        assert_eq!(resolved("172.18.0.2", &["203.0.113.9"]), "203.0.113.9");
        assert_eq!(resolved("172.18.0.2", &["2001:db8::1"]), "2001:db8::1");
        assert_eq!(resolved("172.18.0.2", &[]), "172.18.0.2");
    }

    #[test]
    fn ignores_the_header_from_anyone_else() {
        assert_eq!(resolved("203.0.113.9", &["192.0.2.1"]), "203.0.113.9");
    }

    #[test]
    fn does_not_believe_addresses_the_client_made_up() {
        let chain = ["192.0.2.1, 203.0.113.9", "198.51.100.7"];
        assert_eq!(resolved("172.18.0.2", &chain), "203.0.113.9");
        assert_eq!(
            resolved("172.18.0.2", &["192.0.2.1, junk"]),
            "172.18.0.2",
            "an unreadable hop hides everything before it"
        );
    }
}
