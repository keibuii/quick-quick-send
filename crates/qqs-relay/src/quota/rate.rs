//! Token-bucket rate limits per network: `count` requests per `per`, with
//! bursts up to `count`.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::{IpPrefix, Ipv6Blocks};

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
    blocks: Ipv6Blocks,
    buckets: Mutex<HashMap<IpPrefix, Bucket>>,
}

impl RateLimiter {
    pub(super) fn new(policy: RatePolicy, blocks: Ipv6Blocks) -> Self {
        Self {
            policy,
            blocks,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    /// Takes one token for `ip` and each block around it, or none and says
    /// how long until all of them have one.
    pub(super) fn acquire(&self, ip: IpPrefix, now: Instant) -> Result<(), Duration> {
        let mut buckets = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        let mut wait = Duration::ZERO;
        let scopes: Vec<_> = self.blocks.scopes(ip).collect();
        for &(key, factor) in &scopes {
            let capacity = self.capacity(factor);
            let bucket = buckets.entry(key).or_insert(Bucket {
                tokens: capacity,
                updated: now,
            });
            bucket.tokens = self.refilled(*bucket, capacity, now);
            bucket.updated = now;
            if bucket.tokens < 1.0 {
                wait = wait.max(self.policy.per.mul_f64((1.0 - bucket.tokens) / capacity));
            }
        }
        if !wait.is_zero() {
            return Err(wait);
        }
        for (key, _) in scopes {
            if let Some(bucket) = buckets.get_mut(&key) {
                bucket.tokens -= 1.0;
            }
        }
        Ok(())
    }

    /// How long until `key` has a token, without taking one.
    pub(super) fn peek(&self, key: IpPrefix, now: Instant) -> Result<(), Duration> {
        let capacity = self.capacity(self.blocks.factor(key));
        let buckets = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        let tokens = buckets
            .get(&key)
            .map_or(capacity, |bucket| self.refilled(*bucket, capacity, now));
        if tokens >= 1.0 {
            Ok(())
        } else {
            Err(self.policy.per.mul_f64((1.0 - tokens) / capacity))
        }
    }

    /// Forgets buckets that have refilled: they behave like new ones.
    pub(super) fn prune(&self, now: Instant) {
        let mut buckets = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        buckets.retain(|&key, bucket| {
            let capacity = self.capacity(self.blocks.factor(key));
            self.refilled(*bucket, capacity, now) < capacity
        });
    }

    fn capacity(&self, factor: u32) -> f64 {
        f64::from(self.policy.count) * f64::from(factor)
    }

    fn refilled(&self, bucket: Bucket, capacity: f64, now: Instant) -> f64 {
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

    /// The `n`th `/64` of one `/56`.
    fn net(n: u16) -> IpPrefix {
        IpPrefix::from(IpAddr::from([0x2001, 0xdb8, 0, n, 0, 0, 0, 1]))
    }

    #[test]
    fn networks_of_one_56_share_its_multiple() {
        let blocks = Ipv6Blocks {
            per_56: 3,
            per_48: 100,
        };
        let limiter = RateLimiter::new(
            RatePolicy {
                count: 2,
                per: Duration::from_secs(60),
            },
            blocks,
        );
        let start = Instant::now();
        for n in 0..6 {
            assert!(limiter.acquire(net(n), start).is_ok(), "request {n}");
        }
        assert!(
            limiter.acquire(net(6), start).is_err(),
            "the /56 has used 3 × 2"
        );
        let other_56 = IpPrefix::from(IpAddr::from([0x2001, 0xdb8, 0, 0x100, 0, 0, 0, 1]));
        assert!(limiter.acquire(other_56, start).is_ok());
    }

    #[test]
    fn allows_a_burst_then_paces_and_keeps_networks_apart() {
        let limiter = RateLimiter::new(
            RatePolicy {
                count: 2,
                per: Duration::from_secs(60),
            },
            Ipv6Blocks::NONE,
        );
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
        let limiter = RateLimiter::new(
            RatePolicy {
                count: 1,
                per: Duration::from_secs(10),
            },
            Ipv6Blocks::NONE,
        );
        let start = Instant::now();
        assert!(limiter.acquire(key(1), start).is_ok());
        limiter.prune(start + Duration::from_secs(5));
        assert_eq!(limiter.len(), 1);
        limiter.prune(start + Duration::from_secs(10));
        assert_eq!(limiter.len(), 0);
    }
}
