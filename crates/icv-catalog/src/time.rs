//! Times and calendar dates.
//!
//! The catalog stores instants as milliseconds since the Unix epoch. The
//! timeline is ordered by a *local* time (the wall clock where a photo was
//! taken, also counted in milliseconds from the epoch as if it were UTC),
//! and its days and months are cut from that same number.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Milliseconds in a day.
pub const DAY_MS: i64 = 86_400_000;

/// The current time in milliseconds since the Unix epoch.
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

/// Where the time comes from: the system clock, or one that tests move
/// forward.
///
/// Everything that judges time windows (sessions, locks, challenges,
/// schedules) reads one clock, so a test can let "fifteen minutes pass"
/// by moving it instead of sleeping, and nothing depends on how fast the
/// machine runs. A movable clock still runs with the system clock; moving
/// it adds to both its wall-clock time ([`Clock::now_ms`]) and its
/// monotonic time ([`Clock::instant`]).
#[derive(Debug, Clone, Default)]
pub struct Clock(Option<Arc<Shift>>);

#[derive(Debug, Default)]
struct Shift {
    /// Added to the system clock, in milliseconds.
    ms: AtomicI64,
    /// The local time zone's offset from UTC, when it is fixed.
    local_offset_ms: Option<i64>,
}

impl Clock {
    /// The system clock.
    pub fn system() -> Self {
        Self(None)
    }

    /// A clock that starts at the system time and can be moved forward
    /// with [`Clock::advance`] (for tests).
    pub fn movable() -> Self {
        Self(Some(Arc::new(Shift::default())))
    }

    /// A movable clock whose local time of day is `time_of_day` now (a
    /// fixed time zone, so schedules do not depend on when tests run).
    pub fn movable_at_local(time_of_day: Duration) -> Self {
        let now = now_ms();
        let want = i64::try_from(time_of_day.as_millis()).unwrap_or(0);
        let offset = want - now.rem_euclid(DAY_MS);
        Self(Some(Arc::new(Shift {
            ms: AtomicI64::new(0),
            local_offset_ms: Some(offset),
        })))
    }

    fn shift_ms(&self) -> i64 {
        self.0.as_ref().map_or(0, |s| s.ms.load(Ordering::SeqCst))
    }

    /// Milliseconds since the Unix epoch.
    pub fn now_ms(&self) -> i64 {
        now_ms().saturating_add(self.shift_ms())
    }

    /// Monotonic time, for deadlines in memory.
    pub fn instant(&self) -> Instant {
        let now = Instant::now();
        let shift = u64::try_from(self.shift_ms()).unwrap_or(0);
        now.checked_add(Duration::from_millis(shift)).unwrap_or(now)
    }

    /// The local time zone's offset from UTC, when this clock fixes it.
    pub fn local_offset_ms(&self) -> Option<i64> {
        self.0.as_ref().and_then(|s| s.local_offset_ms)
    }

    /// Moves a movable clock forward. Panics on the system clock: only
    /// tests move time.
    pub fn advance(&self, by: Duration) {
        let s = self.0.as_ref().expect("only a movable clock can be moved");
        let ms = i64::try_from(by.as_millis()).unwrap_or(i64::MAX);
        s.ms.fetch_add(ms, Ordering::SeqCst);
    }
}

/// Days since 1970-01-01 of a proleptic Gregorian date.
/// (H. Hinnant's `days_from_civil`.)
pub fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let y = i64::from(year) - i64::from(month <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The proleptic Gregorian date of a day number (days since 1970-01-01).
pub fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    (
        i32::try_from(year).unwrap_or(if year < 0 { i32::MIN } else { i32::MAX }),
        u32::try_from(m).unwrap_or(1),
        u32::try_from(d).unwrap_or(1),
    )
}

/// The day number of a local time in milliseconds (rounded down, also
/// before 1970).
pub fn day_number(local_ms: i64) -> i64 {
    local_ms.div_euclid(DAY_MS)
}

/// A calendar day of the local capture time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Day {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl Day {
    pub fn from_number(days: i64) -> Self {
        let (year, month, day) = civil_from_days(days);
        Self { year, month, day }
    }

    pub fn of_local_ms(local_ms: i64) -> Self {
        Self::from_number(day_number(local_ms))
    }

    pub fn number(self) -> i64 {
        days_from_civil(self.year, self.month, self.day)
    }

    /// The first local millisecond of the day.
    pub fn start_ms(self) -> i64 {
        self.number() * DAY_MS
    }

    /// The first local millisecond after the day.
    pub fn end_ms(self) -> i64 {
        (self.number() + 1) * DAY_MS
    }

    pub fn month(self) -> Month {
        Month {
            year: self.year,
            month: self.month,
        }
    }
}

impl fmt::Display for Day {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// A calendar month of the local capture time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Month {
    pub year: i32,
    pub month: u32,
}

impl Month {
    /// The first local millisecond of the month.
    pub fn start_ms(self) -> i64 {
        days_from_civil(self.year, self.month, 1) * DAY_MS
    }

    /// The first local millisecond after the month.
    pub fn end_ms(self) -> i64 {
        let (year, month) = if self.month == 12 {
            (self.year.saturating_add(1), 1)
        } else {
            (self.year, self.month + 1)
        };
        days_from_civil(year, month, 1) * DAY_MS
    }
}

impl fmt::Display for Month {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}", self.year, self.month)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_movable_clock_moves_both_kinds_of_time() {
        let c = Clock::movable();
        let (wall, mono) = (c.now_ms(), c.instant());
        c.advance(Duration::from_secs(3600));
        assert!(c.now_ms() - wall >= 3_600_000);
        assert!(c.instant().duration_since(mono) >= Duration::from_secs(3600));
        // Clones share it.
        let d = c.clone();
        d.advance(Duration::from_secs(60));
        assert!(c.now_ms() - wall >= 3_660_000);
        assert_eq!(Clock::system().local_offset_ms(), None);
        let noon = Clock::movable_at_local(Duration::from_secs(12 * 3600));
        let local = noon.now_ms() + noon.local_offset_ms().unwrap();
        let tod = local.rem_euclid(DAY_MS);
        assert!((43_200_000..43_200_000 + 60_000).contains(&tod), "{tod}");
    }

    #[test]
    #[should_panic(expected = "only a movable clock")]
    fn the_system_clock_does_not_move() {
        Clock::system().advance(Duration::from_secs(1));
    }

    #[test]
    fn civil_round_trip() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(days_from_civil(2000, 3, 1), 11_017);
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
        for days in (-800_000..800_000).step_by(997) {
            let (y, m, d) = civil_from_days(days);
            assert_eq!(days_from_civil(y, m, d), days);
        }
        assert_eq!(civil_from_days(days_from_civil(2024, 2, 29)), (2024, 2, 29));
    }

    #[test]
    fn days_and_months() {
        let before_epoch = -1;
        assert_eq!(Day::of_local_ms(before_epoch).to_string(), "1969-12-31");
        let day = Day::of_local_ms(days_from_civil(2023, 12, 31) * DAY_MS + 5);
        assert_eq!(day.to_string(), "2023-12-31");
        assert_eq!(day.end_ms(), days_from_civil(2024, 1, 1) * DAY_MS);
        let month = day.month();
        assert_eq!(month.to_string(), "2023-12");
        assert_eq!(month.end_ms(), days_from_civil(2024, 1, 1) * DAY_MS);
        assert_eq!(month.start_ms(), days_from_civil(2023, 12, 1) * DAY_MS);
    }
}
