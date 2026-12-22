//! `server.allowed_origins`: which web origins may use the relay (REST, WS, WT).
//!
//! A request without `Origin` is refused: browsers always send it on CORS
//! requests, POSTs, WebSocket upgrades and WebTransport sessions, so its absence
//! means a non-browser client or a stripped request, neither of which the PWA
//! produces. The exception is a REST GET, which carries none when the page and
//! the relay share one origin (`http/origin.rs`).

use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct OriginPolicy {
    allowed: Arc<[String]>,
}

impl OriginPolicy {
    #[must_use]
    pub fn new(allowed: &[String]) -> Self {
        Self {
            allowed: allowed.iter().map(|o| normalize(o)).collect(),
        }
    }

    #[must_use]
    pub fn allows(&self, origin: &str) -> bool {
        let origin = normalize(origin);
        self.allowed.contains(&origin)
    }
}

/// Origins are compared case-insensitively and without a trailing slash.
fn normalize(origin: &str) -> String {
    origin.trim_end_matches('/').to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins_match_exactly_up_to_case_and_trailing_slash() {
        let policy = OriginPolicy::new(&["https://App.example.com".into()]);
        assert!(policy.allows("https://app.example.com"));
        assert!(policy.allows("https://app.example.com/"));
        assert!(!policy.allows("http://app.example.com"));
        assert!(!policy.allows("https://app.example.com:8443"));
        assert!(!policy.allows("https://evil.example.com"));
        assert!(!policy.allows("null"));
    }
}
