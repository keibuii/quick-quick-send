//! `QuotaManager`: what one network (IPv4 address or IPv6 `/64`) may use
//! per 24-hour window, how many rooms it may keep open, and how fast it may
//! create or join rooms (docs/design/07-limits-and-quota.md, `[per_ip]`).
//! All of it is also counted per IPv6 block ([`Ipv6Blocks`]).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::rate::{RateLimiter, RatePolicy};
use super::{IpPrefix, Ipv6Blocks, QuotaError};

const WINDOW: Duration = Duration::from_secs(24 * 3600);

/// The one key of the relay-wide failed lookup limit.
const EVERYONE: IpPrefix = IpPrefix::V4(0);

#[derive(Debug, Clone, Copy)]
pub struct IpLimits {
    pub max_open_rooms: u32,
    /// Bytes announced (`FILE_ANNOUNCE`) per window.
    pub daily_upload: u64,
    /// Bytes the relay sends out for files this network owns, per window.
    pub daily_egress: u64,
    pub room_create_rate: RatePolicy,
    pub join_rate: RatePolicy,
    pub ipv6_blocks: Ipv6Blocks,
    /// `JOIN_ROOM`s naming no open room, from everyone together.
    pub failed_lookup_rate: RatePolicy,
}

impl IpLimits {
    /// No limit at all, for the benchmark build.
    #[must_use]
    pub fn unlimited() -> Self {
        let rate = RatePolicy {
            count: u32::MAX,
            per: Duration::from_secs(1),
        };
        Self {
            max_open_rooms: u32::MAX,
            daily_upload: u64::MAX,
            daily_egress: u64::MAX,
            room_create_rate: rate,
            join_rate: rate,
            ipv6_blocks: Ipv6Blocks::NONE,
            failed_lookup_rate: rate,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Usage {
    window_start: Instant,
    upload: u64,
    egress: u64,
    open_rooms: u32,
}

impl Usage {
    fn new(now: Instant) -> Self {
        Self {
            window_start: now,
            upload: 0,
            egress: 0,
            open_rooms: 0,
        }
    }

    /// Starts a new window once the current one is over.
    fn roll(&mut self, now: Instant) {
        if now.saturating_duration_since(self.window_start) >= WINDOW {
            self.window_start = now;
            self.upload = 0;
            self.egress = 0;
        }
    }

    fn window_left(&self, now: Instant) -> Duration {
        WINDOW.saturating_sub(now.saturating_duration_since(self.window_start))
    }
}

#[derive(Debug)]
pub struct QuotaManager {
    limits: IpLimits,
    usage: Mutex<HashMap<IpPrefix, Usage>>,
    creates: RateLimiter,
    joins: RateLimiter,
    failed_lookups: RateLimiter,
}

impl QuotaManager {
    #[must_use]
    pub fn new(limits: IpLimits) -> Self {
        Self {
            limits,
            usage: Mutex::new(HashMap::new()),
            creates: RateLimiter::new(limits.room_create_rate, limits.ipv6_blocks),
            joins: RateLimiter::new(limits.join_rate, limits.ipv6_blocks),
            failed_lookups: RateLimiter::new(limits.failed_lookup_rate, Ipv6Blocks::NONE),
        }
    }

    pub fn check_create_rate(&self, ip: IpPrefix, now: Instant) -> Result<(), QuotaError> {
        let acquired = self.creates.acquire(ip, now);
        acquired.map_err(|retry_after| QuotaError::RateLimited { retry_after })
    }

    pub fn check_join_rate(&self, ip: IpPrefix, now: Instant) -> Result<(), QuotaError> {
        let acquired = self.joins.acquire(ip, now);
        acquired.map_err(|retry_after| QuotaError::RateLimited { retry_after })
    }

    /// Room codes have 4 digits: many networks guessing together could find
    /// open rooms quickly even under each one's `join_rate`. Once the relay
    /// has seen `failed_lookup_rate` misses, every room lookup waits.
    pub fn check_lookups(&self, now: Instant) -> Result<(), QuotaError> {
        let available = self.failed_lookups.peek(EVERYONE, now);
        available.map_err(|retry_after| QuotaError::RateLimited { retry_after })
    }

    /// Counts a `JOIN_ROOM` or seat check that named no open room.
    pub fn lookup_failed(&self, now: Instant) {
        // Past the limit there is nothing more to take: lookups already wait.
        let _ = self.failed_lookups.acquire(EVERYONE, now);
    }

    /// Counts a new room against `ip` (and its IPv6 blocks) until the
    /// returned guard is dropped.
    pub fn open_room(self: &Arc<Self>, ip: IpPrefix, now: Instant) -> Result<OpenRoom, QuotaError> {
        let blocks = self.limits.ipv6_blocks;
        let max = self.limits.max_open_rooms;
        let mut usage = self.lock();
        let full = blocks.scopes(ip).any(|(key, factor)| {
            usage.get(&key).map_or(0, |u| u.open_rooms) >= max.saturating_mul(factor)
        });
        if full {
            return Err(QuotaError::TooManyRooms);
        }
        for (key, _) in blocks.scopes(ip) {
            usage
                .entry(key)
                .or_insert_with(|| Usage::new(now))
                .open_rooms += 1;
        }
        Ok(OpenRoom {
            quota: Arc::clone(self),
            ip,
        })
    }

    /// Admits a file of `size` bytes that will cost about `egress` bytes,
    /// counting its size against today's upload.
    pub fn reserve_file(
        &self,
        ip: IpPrefix,
        size: u64,
        egress: u64,
        now: Instant,
    ) -> Result<(), QuotaError> {
        let limits = &self.limits;
        let mut usage = self.lock();
        let mut retry_after = None;
        for (key, factor) in limits.ipv6_blocks.scopes(ip) {
            let entry = usage.entry(key).or_insert_with(|| Usage::new(now));
            entry.roll(now);
            let factor = u64::from(factor);
            let fits = entry.upload.saturating_add(size)
                <= limits.daily_upload.saturating_mul(factor)
                && entry.egress.saturating_add(egress)
                    <= limits.daily_egress.saturating_mul(factor);
            if !fits {
                retry_after = retry_after.max(Some(entry.window_left(now)));
            }
        }
        if let Some(retry_after) = retry_after {
            return Err(QuotaError::IpQuotaExceeded { retry_after });
        }
        for (key, _) in limits.ipv6_blocks.scopes(ip) {
            if let Some(entry) = usage.get_mut(&key) {
                entry.upload += size;
            }
        }
        Ok(())
    }

    /// Counts bytes sent out for a file `ip` owns; fails once over the limit
    /// of the network or of a block around it.
    pub fn add_egress(&self, ip: IpPrefix, bytes: u64, now: Instant) -> Result<(), QuotaError> {
        let limits = &self.limits;
        let mut usage = self.lock();
        let mut retry_after = None;
        for (key, factor) in limits.ipv6_blocks.scopes(ip) {
            let entry = usage.entry(key).or_insert_with(|| Usage::new(now));
            entry.roll(now);
            entry.egress = entry.egress.saturating_add(bytes);
            if entry.egress > limits.daily_egress.saturating_mul(u64::from(factor)) {
                retry_after = retry_after.max(Some(entry.window_left(now)));
            }
        }
        match retry_after {
            Some(retry_after) => Err(QuotaError::IpQuotaExceeded { retry_after }),
            None => Ok(()),
        }
    }

    /// Forgets networks with no open room whose window is over.
    pub fn prune(&self, now: Instant) {
        self.lock().retain(|_, usage| {
            usage.roll(now);
            usage.open_rooms > 0 || usage.upload > 0 || usage.egress > 0
        });
        self.creates.prune(now);
        self.joins.prune(now);
        self.failed_lookups.prune(now);
    }

    fn close_room(&self, ip: IpPrefix) {
        let mut usage = self.lock();
        for (key, _) in self.limits.ipv6_blocks.scopes(ip) {
            if let Some(entry) = usage.get_mut(&key) {
                entry.open_rooms = entry.open_rooms.saturating_sub(1);
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<IpPrefix, Usage>> {
        self.usage.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// A room counted against its creator's network; dropping it frees the slot.
#[derive(Debug)]
pub struct OpenRoom {
    quota: Arc<QuotaManager>,
    ip: IpPrefix,
}

impl Drop for OpenRoom {
    fn drop(&mut self) {
        self.quota.close_room(self.ip);
    }
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;

    use super::*;

    const GIB: u64 = 1 << 30;

    fn ip() -> IpPrefix {
        IpPrefix::from(IpAddr::from([198, 51, 100, 1]))
    }

    fn quota() -> Arc<QuotaManager> {
        Arc::new(QuotaManager::new(IpLimits {
            max_open_rooms: 2,
            daily_upload: 10 * GIB,
            daily_egress: 40 * GIB,
            ..IpLimits::unlimited()
        }))
    }

    #[test]
    fn open_rooms_are_counted_until_dropped() {
        let quota = quota();
        let now = Instant::now();
        let first = quota.open_room(ip(), now).expect("first");
        let _second = quota.open_room(ip(), now).expect("second");
        assert_eq!(
            quota.open_room(ip(), now).err(),
            Some(QuotaError::TooManyRooms)
        );
        drop(first);
        assert!(quota.open_room(ip(), now).is_ok());
    }

    #[test]
    fn networks_of_one_56_share_its_open_rooms() {
        let quota = Arc::new(QuotaManager::new(IpLimits {
            max_open_rooms: 1,
            ipv6_blocks: Ipv6Blocks {
                per_56: 2,
                per_48: 100,
            },
            ..IpLimits::unlimited()
        }));
        let net = |n: u16| IpPrefix::from(IpAddr::from([0x2001, 0xdb8, 0, n, 0, 0, 0, 1]));
        let now = Instant::now();
        let _a = quota.open_room(net(1), now).expect("a");
        let b = quota.open_room(net(2), now).expect("b");
        assert_eq!(
            quota.open_room(net(3), now).err(),
            Some(QuotaError::TooManyRooms)
        );
        drop(b);
        assert!(quota.open_room(net(3), now).is_ok());
    }

    #[test]
    fn lookups_wait_once_the_relay_has_seen_too_many_misses() {
        let quota = Arc::new(QuotaManager::new(IpLimits {
            failed_lookup_rate: RatePolicy {
                count: 2,
                per: Duration::from_secs(60),
            },
            ..IpLimits::unlimited()
        }));
        let now = Instant::now();
        quota.lookup_failed(now);
        assert!(quota.check_lookups(now).is_ok());
        quota.lookup_failed(now);
        assert_eq!(
            quota.check_lookups(now),
            Err(QuotaError::RateLimited {
                retry_after: Duration::from_secs(30)
            })
        );
        assert!(quota.check_lookups(now + Duration::from_secs(30)).is_ok());
    }

    #[test]
    fn upload_and_expected_egress_are_held_to_the_window() {
        let quota = quota();
        let now = Instant::now();
        assert!(quota.reserve_file(ip(), 8 * GIB, 8 * GIB, now).is_ok());
        let refused = quota.reserve_file(ip(), 4 * GIB, 0, now + Duration::from_secs(3600));
        assert_eq!(
            refused.err(),
            Some(QuotaError::IpQuotaExceeded {
                retry_after: Duration::from_secs(23 * 3600)
            })
        );
        assert!(
            quota.reserve_file(ip(), GIB, 41 * GIB, now).is_err(),
            "egress estimate"
        );
        assert!(
            quota.reserve_file(ip(), 4 * GIB, 0, now + WINDOW).is_ok(),
            "new window"
        );
    }

    #[test]
    fn egress_fails_once_over_the_limit() {
        let quota = quota();
        let now = Instant::now();
        assert!(quota.add_egress(ip(), 40 * GIB, now).is_ok());
        assert!(quota.add_egress(ip(), 1, now).is_err());
    }

    #[test]
    fn networks_of_one_56_share_its_daily_bytes() {
        let quota = QuotaManager::new(IpLimits {
            daily_upload: 10 * GIB,
            daily_egress: 40 * GIB,
            ipv6_blocks: Ipv6Blocks {
                per_56: 2,
                per_48: 100,
            },
            ..IpLimits::unlimited()
        });
        let net = |n: u16| IpPrefix::from(IpAddr::from([0x2001, 0xdb8, 0, n, 0, 0, 0, 1]));
        let now = Instant::now();
        for n in 1..=2 {
            assert!(quota.reserve_file(net(n), 10 * GIB, 0, now).is_ok());
            assert!(quota.add_egress(net(n), 40 * GIB, now).is_ok());
        }
        assert!(quota.reserve_file(net(3), GIB, 0, now).is_err());
        assert!(quota.add_egress(net(3), 1, now).is_err());
        assert!(quota.reserve_file(net(0x100), GIB, 0, now).is_ok());
    }

    #[test]
    fn prune_keeps_networks_with_open_rooms() {
        let quota = quota();
        let now = Instant::now();
        let _room = quota.open_room(ip(), now).expect("room");
        let other = IpPrefix::from(IpAddr::from([198, 51, 100, 2]));
        quota.add_egress(other, 1, now).expect("egress");
        quota.prune(now + WINDOW);
        let usage = quota.lock();
        assert!(usage.contains_key(&ip()) && !usage.contains_key(&other));
    }
}
