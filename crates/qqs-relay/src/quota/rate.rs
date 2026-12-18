//! Token-bucket rate limits per network: `count` requests per `per`, with
//! bursts up to `count`.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::IpPrefix;

#[derive(Debug, Clone, Copy)]
pub struct RatePolicy {
    pub count: u32,
    pub per: Duration,
}

#[derive(Debug, Clone, Copy)]
struct Bucket {
    tokens: f64,
    updated: Instant,
}

#[derive(Debug)]
pub(super) struct RateLimiter {
    policy: RatePolicy,
    buckets: Mutex<HashMap<IpPrefix, Bucket>>,
}

impl RateLimiter {
    pub(super) fn new(policy: RatePolicy) -> Self {
        Self {
            policy,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    /// Takes one token for `key`, or says how long until one is free.
    pub(super) fn acquire(&self, key: IpPrefix, now: Instant) -> Result<(), Duration> {
        let capacity = f64::from(self.policy.count);
        let mut buckets = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        let bucket = buckets.entry(key).or_insert(Bucket {
            tokens: capacity,
            updated: now,
        });
        bucket.tokens = self.refilled(*bucket, now);
        bucket.updated = now;
        if bucket.tokens >= 1.0 {
            bucket.tokens -= 1.0;
            Ok(())
        } else {
            Err(self.policy.per.mul_f64((1.0 - bucket.tokens) / capacity))
        }
    }

    /// Forgets buckets that have refilled: they behave like new ones.
    pub(super) fn prune(&self, now: Instant) {
        let capacity = f64::from(self.policy.count);
        let mut buckets = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        buckets.retain(|_, bucket| self.refilled(*bucket, now) < capacity);
    }

    fn refilled(&self, bucket: Bucket, now: Instant) -> f64 {
        let capacity = f64::from(self.policy.count);
        let elapsed = now.saturating_duration_since(bucket.updated);
        let gained = capacity * elapsed.as_secs_f64() / self.policy.per.as_secs_f64();
        (bucket.tokens + gained).min(capacity)
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.buckets.lock().map(|b| b.len()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;

    use super::*;

    fn key(last: u8) -> IpPrefix {
        IpPrefix::from(IpAddr::from([192, 0, 2, last]))
    }

    #[test]
    fn allows_a_burst_then_paces_and_keeps_networks_apart() {
        let limiter = RateLimiter::new(RatePolicy {
            count: 2,
            per: Duration::from_secs(60),
        });
        let start = Instant::now();
        assert!(limiter.acquire(key(1), start).is_ok());
        assert!(limiter.acquire(key(1), start).is_ok());
        assert_eq!(limiter.acquire(key(1), start), Err(Duration::from_secs(30)));
        assert!(limiter.acquire(key(2), start).is_ok());
        assert!(
            limiter
                .acquire(key(1), start + Duration::from_secs(30))
                .is_ok()
        );
    }

    #[test]
    fn prune_forgets_refilled_buckets() {
        let limiter = RateLimiter::new(RatePolicy {
            count: 1,
            per: Duration::from_secs(10),
        });
        let start = Instant::now();
        assert!(limiter.acquire(key(1), start).is_ok());
        limiter.prune(start + Duration::from_secs(5));
        assert_eq!(limiter.len(), 1);
        limiter.prune(start + Duration::from_secs(10));
        assert_eq!(limiter.len(), 0);
    }
}
