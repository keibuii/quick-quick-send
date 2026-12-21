//! `BudgetManager`: the relay's egress per local day and per billing cycle,
//! and the mode it puts new rooms in (docs/design/07-limits-and-quota.md,
//! budget modes). Counters are atomics so the data path never waits.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use qqs_protocol::BudgetMode;

use super::QuotaError;
use super::period::{Calendar, Periods};
use super::store::Snapshot;

#[derive(Debug, Clone)]
pub struct BudgetLimits {
    pub daily_egress: u64,
    pub monthly_egress: u64,
    /// Fraction of either budget from which new rooms get saver limits.
    pub soft_threshold: f64,
    /// Fraction of either budget from which new rooms are refused.
    pub hard_threshold: f64,
    pub billing_cycle_day: i8,
    pub timezone: TimeZone,
}

impl BudgetLimits {
    pub(super) fn unlimited() -> Self {
        Self {
            daily_egress: u64::MAX,
            monthly_egress: u64::MAX,
            soft_threshold: 1.0,
            hard_threshold: 1.0,
            billing_cycle_day: 1,
            timezone: TimeZone::UTC,
        }
    }
}

#[derive(Debug)]
pub struct BudgetManager {
    limits: BudgetLimits,
    calendar: Calendar,
    daily: AtomicU64,
    monthly: AtomicU64,
    periods: Mutex<Periods>,
}

impl BudgetManager {
    #[must_use]
    pub fn new(limits: BudgetLimits) -> Self {
        let calendar = Calendar::new(limits.timezone.clone(), limits.billing_cycle_day);
        let periods = calendar.periods(Timestamp::now());
        Self {
            limits,
            calendar,
            daily: AtomicU64::new(0),
            monthly: AtomicU64::new(0),
            periods: Mutex::new(periods),
        }
    }

    pub fn add_egress(&self, bytes: u64) {
        self.daily.fetch_add(bytes, Ordering::Relaxed);
        self.monthly.fetch_add(bytes, Ordering::Relaxed);
    }

    #[must_use]
    pub fn mode(&self) -> BudgetMode {
        let (daily, monthly) = self.used_fractions();
        let used = daily.max(monthly);
        if used >= self.limits.hard_threshold {
            BudgetMode::Paused
        } else if used >= self.limits.soft_threshold {
            BudgetMode::Saver
        } else {
            BudgetMode::Normal
        }
    }

    /// The mode for a new room, refused while paused.
    pub fn admit_room(&self, now: Timestamp) -> Result<BudgetMode, QuotaError> {
        match self.mode() {
            BudgetMode::Paused => Err(QuotaError::BudgetExhausted {
                retry_after: self.until_unpaused(now),
            }),
            mode => Ok(mode),
        }
    }

    /// Bytes allowed per day and per billing cycle.
    #[must_use]
    pub fn limits(&self) -> (u64, u64) {
        (self.limits.daily_egress, self.limits.monthly_egress)
    }

    /// Bytes counted today and in this billing cycle.
    #[must_use]
    pub fn used(&self) -> (u64, u64) {
        (
            self.daily.load(Ordering::Relaxed),
            self.monthly.load(Ordering::Relaxed),
        )
    }

    /// Starts a new day or cycle when the calendar says so.
    pub(super) fn roll(&self, now: Timestamp) {
        let current = self.calendar.periods(now);
        let mut periods = self.periods.lock().unwrap_or_else(|e| e.into_inner());
        if current.day != periods.day {
            self.daily.store(0, Ordering::Relaxed);
        }
        if current.cycle != periods.cycle {
            self.monthly.store(0, Ordering::Relaxed);
        }
        *periods = current;
    }

    pub(super) fn snapshot(&self) -> Snapshot {
        let periods = *self.periods.lock().unwrap_or_else(|e| e.into_inner());
        let (daily_egress, monthly_egress) = self.used();
        Snapshot {
            day: periods.day,
            daily_egress,
            cycle: periods.cycle,
            monthly_egress,
        }
    }

    /// Takes back saved counters that belong to the current periods.
    pub(super) fn restore(&self, saved: &Snapshot, now: Timestamp) {
        let current = self.calendar.periods(now);
        if saved.day == current.day {
            self.daily.fetch_add(saved.daily_egress, Ordering::Relaxed);
        }
        if saved.cycle == current.cycle {
            self.monthly
                .fetch_add(saved.monthly_egress, Ordering::Relaxed);
        }
    }

    fn used_fractions(&self) -> (f64, f64) {
        let (daily, monthly) = self.used();
        (
            fraction(daily, self.limits.daily_egress),
            fraction(monthly, self.limits.monthly_egress),
        )
    }

    /// Until every exhausted budget has been reset.
    fn until_unpaused(&self, now: Timestamp) -> Duration {
        let (daily, monthly) = self.used_fractions();
        let hard = self.limits.hard_threshold;
        let mut wait = Duration::ZERO;
        if daily >= hard {
            wait = wait.max(self.calendar.until_next_day(now));
        }
        if monthly >= hard {
            wait = wait.max(self.calendar.until_next_cycle(now));
        }
        wait
    }
}

fn fraction(used: u64, budget: u64) -> f64 {
    used as f64 / budget.max(1) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn budget() -> BudgetManager {
        BudgetManager::new(BudgetLimits {
            daily_egress: 100,
            monthly_egress: 1000,
            soft_threshold: 0.8,
            hard_threshold: 1.0,
            billing_cycle_day: 1,
            timezone: TimeZone::UTC,
        })
    }

    #[test]
    fn mode_follows_the_most_used_budget() {
        let budget = budget();
        assert_eq!(budget.mode(), BudgetMode::Normal);
        budget.add_egress(80);
        assert_eq!(budget.mode(), BudgetMode::Saver);
        budget.add_egress(20);
        let now: Timestamp = "2026-12-18T23:00:00Z".parse().expect("time");
        assert_eq!(
            budget.admit_room(now),
            Err(QuotaError::BudgetExhausted {
                retry_after: Duration::from_secs(3600)
            })
        );
    }

    #[test]
    fn a_new_day_resets_the_daily_budget_only() {
        let budget = budget();
        let day_one: Timestamp = "2026-12-18T12:00:00Z".parse().expect("time");
        budget.roll(day_one);
        budget.add_egress(100);
        budget.roll("2026-12-19T00:00:01Z".parse().expect("time"));
        assert_eq!(budget.used(), (0, 100));
        assert_eq!(budget.mode(), BudgetMode::Normal);
    }

    #[test]
    fn restore_keeps_only_current_periods() {
        let budget = budget();
        let now: Timestamp = "2026-12-18T12:00:00Z".parse().expect("time");
        budget.roll(now);
        let mut saved = budget.snapshot();
        saved.daily_egress = 5;
        saved.monthly_egress = 50;
        saved.day = saved.day.yesterday().expect("date");
        budget.restore(&saved, now);
        assert_eq!(budget.used(), (0, 50));
    }
}
