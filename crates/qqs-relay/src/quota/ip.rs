//! `QuotaManager`: what one network (IPv4 address or IPv6 `/64`) may use
//! per 24-hour window, how many rooms it may keep open, and how fast it may
//! create or join rooms (docs/design/07-limits-and-quota.md, `[per_ip]`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::rate::{RateLimiter, RatePolicy};
use super::{IpPrefix, QuotaError};

const WINDOW: Duration = Duration::from_secs(24 * 3600);

#[derive(Debug, Clone, Copy)]
pub struct IpLimits {
    pub max_open_rooms: u32,
    /// Bytes announced (`FILE_ANNOUNCE`) per window.
    pub daily_upload: u64,
    /// Bytes the relay sends out for files this network owns, per window.
    pub daily_egress: u64,
    pub room_create_rate: RatePolicy,
    pub join_rate: RatePolicy,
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
}

impl QuotaManager {
    #[must_use]
    pub fn new(limits: IpLimits) -> Self {
        Self {
            limits,
            usage: Mutex::new(HashMap::new()),
            creates: RateLimiter::new(limits.room_create_rate),
            joins: RateLimiter::new(limits.join_rate),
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

    /// Counts a new room against `ip` until the returned guard is dropped.
    pub fn open_room(self: &Arc<Self>, ip: IpPrefix, now: Instant) -> Result<OpenRoom, QuotaError> {
        let mut usage = self.lock();
        let entry = usage.entry(ip).or_insert_with(|| Usage::new(now));
        if entry.open_rooms >= self.limits.max_open_rooms {
            return Err(QuotaError::TooManyRooms);
        }
        entry.open_rooms += 1;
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
        let mut usage = self.lock();
        let entry = usage.entry(ip).or_insert_with(|| Usage::new(now));
        entry.roll(now);
        let fits = entry.upload.saturating_add(size) <= self.limits.daily_upload
            && entry.egress.saturating_add(egress) <= self.limits.daily_egress;
        if !fits {
            let retry_after = entry.window_left(now);
            return Err(QuotaError::IpQuotaExceeded { retry_after });
        }
        entry.upload += size;
        Ok(())
    }

    /// Counts bytes sent out for a file `ip` owns; fails once over the limit.
    pub fn add_egress(&self, ip: IpPrefix, bytes: u64, now: Instant) -> Result<(), QuotaError> {
        let mut usage = self.lock();
        let entry = usage.entry(ip).or_insert_with(|| Usage::new(now));
        entry.roll(now);
        entry.egress = entry.egress.saturating_add(bytes);
        if entry.egress > self.limits.daily_egress {
            let retry_after = entry.window_left(now);
            return Err(QuotaError::IpQuotaExceeded { retry_after });
        }
        Ok(())
    }

    /// Forgets networks with no open room whose window is over.
    pub fn prune(&self, now: Instant) {
        self.lock().retain(|_, usage| {
            usage.roll(now);
            usage.open_rooms > 0 || usage.upload > 0 || usage.egress > 0
        });
        self.creates.prune(now);
        self.joins.prune(now);
    }

    fn close_room(&self, ip: IpPrefix) {
        if let Some(usage) = self.lock().get_mut(&ip) {
            usage.open_rooms = usage.open_rooms.saturating_sub(1);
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
