//! Per-IP quotas, rate limits and the server's egress budget
//! (docs/design/07-limits-and-quota.md). A leaf module: callers pass the
//! time in, so every rule is testable without sockets or a real clock.

mod blocks;
mod budget;
mod connections;
mod ip;
mod pacer;
mod period;
mod rate;
mod store;
mod transfers;

pub use blocks::Ipv6Blocks;
pub use budget::{BudgetLimits, BudgetManager};
pub use connections::{ConnectionGate, ConnectionPermit};
pub use ip::{IpLimits, OpenRoom, QuotaManager};
pub use pacer::{EgressPacer, RoomPacer};
pub use rate::RatePolicy;
pub use transfers::{Busy, TransferCapacity, TransferSlot};

use std::fmt;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use qqs_protocol::ErrorCode;

/// The unit quotas are counted by: an IPv4 address, or an IPv6 `/64`
/// (one home or phone usually owns a whole `/64`). `Debug` hides it: raw
/// IPs are never logged.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum IpPrefix {
    V4(u32),
    /// The upper 64 bits.
    V6(u64),
    /// A `/56` or `/48` holding many networks ([`Ipv6Blocks`]); `upper`
    /// keeps only the top `len` bits.
    V6Block {
        upper: u64,
        len: u8,
    },
}

impl From<IpAddr> for IpPrefix {
    fn from(ip: IpAddr) -> Self {
        match ip.to_canonical() {
            IpAddr::V4(v4) => Self::V4(v4.to_bits()),
            IpAddr::V6(v6) => Self::V6((v6.to_bits() >> 64) as u64),
        }
    }
}

impl fmt::Debug for IpPrefix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("IpPrefix(..)")
    }
}

/// Why a request is refused, with how long to wait when waiting helps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum QuotaError {
    #[error("too many requests")]
    RateLimited { retry_after: Duration },
    #[error("per-IP quota exceeded")]
    IpQuotaExceeded { retry_after: Duration },
    #[error("too many open rooms from this network")]
    TooManyRooms,
    #[error("the relay's egress budget is used up")]
    BudgetExhausted { retry_after: Duration },
}

impl QuotaError {
    /// The wire code (docs/design/07-limits-and-quota.md, error codes).
    #[must_use]
    pub fn code(self) -> ErrorCode {
        match self {
            Self::RateLimited { .. } => ErrorCode::RateLimited,
            Self::IpQuotaExceeded { .. } | Self::TooManyRooms => ErrorCode::IpQuotaExceeded,
            Self::BudgetExhausted { .. } => ErrorCode::BudgetExhausted,
        }
    }

    /// Whole seconds, rounded up, for `retry_after`.
    #[must_use]
    pub fn retry_after_secs(self) -> Option<u32> {
        let wait = match self {
            Self::RateLimited { retry_after }
            | Self::IpQuotaExceeded { retry_after }
            | Self::BudgetExhausted { retry_after } => retry_after,
            Self::TooManyRooms => return None,
        };
        let secs = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
        Some(u32::try_from(secs).unwrap_or(u32::MAX))
    }
}

/// Both managers, shared by the REST API, sessions and rooms.
#[derive(Debug, Clone)]
pub struct Quotas {
    pub per_ip: Arc<QuotaManager>,
    pub budget: Arc<BudgetManager>,
    pub egress: Arc<EgressPacer>,
    pub connections: Arc<ConnectionGate>,
    pub transfers: Arc<TransferCapacity>,
}

impl Quotas {
    /// No limits at all, for the benchmark build.
    #[must_use]
    pub fn unlimited() -> Self {
        Self {
            per_ip: Arc::new(QuotaManager::new(IpLimits::unlimited())),
            budget: Arc::new(BudgetManager::new(BudgetLimits::unlimited())),
            egress: Arc::new(EgressPacer::unlimited()),
            connections: Arc::new(ConnectionGate::unlimited()),
            transfers: Arc::new(TransferCapacity::unlimited()),
        }
    }

    /// Rolls the budget periods, forgets idle networks and saves the budget
    /// to `state_file` every `every`, until the runtime stops.
    pub async fn maintain(self, state_file: Option<PathBuf>, every: Duration) {
        if let Some(path) = &state_file {
            self.restore(path);
        }
        let mut ticks = tokio::time::interval(every);
        loop {
            ticks.tick().await;
            self.budget.roll(jiff::Timestamp::now());
            self.per_ip.prune(Instant::now());
            if let Some(path) = state_file.clone() {
                self.save(path).await;
            }
        }
    }

    pub async fn save(&self, path: PathBuf) {
        let snapshot = self.budget.snapshot();
        let saved = tokio::task::spawn_blocking(move || store::save(&path, &snapshot));
        if let Ok(Err(err)) = saved.await {
            tracing::warn!(%err, "cannot save the egress budget");
        }
    }

    fn restore(&self, path: &std::path::Path) {
        match store::load(path) {
            Ok(Some(snapshot)) => self.budget.restore(&snapshot, jiff::Timestamp::now()),
            Ok(None) => {}
            Err(err) => tracing::warn!(%err, "cannot read the saved egress budget"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipv6_counts_per_64_and_mapped_ipv4_as_ipv4() {
        let a: IpAddr = "2001:db8:1:2::1".parse().expect("ip");
        let b: IpAddr = "2001:db8:1:2:ffff::9".parse().expect("ip");
        let c: IpAddr = "2001:db8:1:3::1".parse().expect("ip");
        assert_eq!(IpPrefix::from(a), IpPrefix::from(b));
        assert_ne!(IpPrefix::from(a), IpPrefix::from(c));
        let v4: IpAddr = "192.0.2.7".parse().expect("ip");
        let mapped: IpAddr = "::ffff:192.0.2.7".parse().expect("ip");
        assert_eq!(IpPrefix::from(v4), IpPrefix::from(mapped));
        assert_ne!(
            IpPrefix::from(v4),
            IpPrefix::from(IpAddr::from([192, 0, 2, 8]))
        );
    }

    #[test]
    fn retry_after_rounds_up() {
        let err = QuotaError::RateLimited {
            retry_after: Duration::from_millis(1500),
        };
        assert_eq!(err.retry_after_secs(), Some(2));
        assert_eq!(QuotaError::TooManyRooms.retry_after_secs(), None);
    }
}
