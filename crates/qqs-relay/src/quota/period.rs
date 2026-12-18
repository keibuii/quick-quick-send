//! Budget periods: the local day and the billing cycle, which starts on
//! `billing_cycle_day` of each month (docs/design/07-limits-and-quota.md).

use std::time::Duration;

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;

/// Used if a date computation fails, which only happens at jiff's date range limits.
const FALLBACK_WAIT: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Periods {
    pub(super) day: Date,
    /// First day of the current billing cycle.
    pub(super) cycle: Date,
}

#[derive(Debug, Clone)]
pub(super) struct Calendar {
    timezone: TimeZone,
    /// 1..=28, so every month has it (checked by the config).
    cycle_day: i8,
}

impl Calendar {
    pub(super) fn new(timezone: TimeZone, cycle_day: i8) -> Self {
        Self {
            timezone,
            cycle_day,
        }
    }

    pub(super) fn periods(&self, now: Timestamp) -> Periods {
        let day = self.local_date(now);
        let this_month = self.cycle_start_in(day);
        let cycle = if day.day() >= self.cycle_day {
            this_month
        } else {
            day.first_of_month()
                .yesterday()
                .map_or(this_month, |last_month| self.cycle_start_in(last_month))
        };
        Periods { day, cycle }
    }

    pub(super) fn until_next_day(&self, now: Timestamp) -> Duration {
        let next = self.local_date(now).tomorrow().ok();
        self.until(next, now)
    }

    pub(super) fn until_next_cycle(&self, now: Timestamp) -> Duration {
        let cycle = self.periods(now).cycle;
        let next = cycle.last_of_month().tomorrow().ok();
        self.until(next.map(|month| self.cycle_start_in(month)), now)
    }

    fn local_date(&self, now: Timestamp) -> Date {
        now.to_zoned_datetime(self.timezone.clone()).date()
    }

    fn cycle_start_in(&self, month: Date) -> Date {
        month.with().day(self.cycle_day).build().unwrap_or(month)
    }

    /// Time from `now` to the local midnight that starts `date`.
    fn until(&self, date: Option<Date>, now: Timestamp) -> Duration {
        date.and_then(|d| d.to_zoned_datetime(self.timezone.clone()).ok())
            .and_then(|start| Duration::try_from(now.duration_until(start.timestamp())).ok())
            .unwrap_or(FALLBACK_WAIT)
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn saigon(cycle_day: i8) -> Calendar {
        let timezone = TimeZone::get("Asia/Ho_Chi_Minh").expect("bundled tzdb");
        Calendar::new(timezone, cycle_day)
    }

    fn at(utc: &str) -> Timestamp {
        utc.parse().expect("timestamp")
    }

    #[test]
    fn local_day_follows_the_time_zone() {
        // 18:00 UTC is already 01:00 the next day in UTC+7.
        let periods = saigon(1).periods(at("2026-12-18T18:00:00Z"));
        assert_eq!(periods.day, date(2026, 12, 19));
        let wait = saigon(1).until_next_day(at("2026-12-18T16:00:00Z"));
        assert_eq!(wait, Duration::from_secs(3600));
    }

    #[test]
    fn billing_cycle_starts_on_its_day() {
        let calendar = saigon(15);
        assert_eq!(
            calendar.periods(at("2026-12-20T00:00:00Z")).cycle,
            date(2026, 12, 15)
        );
        assert_eq!(
            calendar.periods(at("2026-12-10T00:00:00Z")).cycle,
            date(2026, 11, 15)
        );
        assert_eq!(
            calendar.periods(at("2026-01-10T00:00:00Z")).cycle,
            date(2025, 12, 15)
        );
        // 23:00 local on the 14th: the next cycle starts in one hour.
        let wait = calendar.until_next_cycle(at("2026-12-14T16:00:00Z"));
        assert_eq!(wait, Duration::from_secs(3600));
    }
}
