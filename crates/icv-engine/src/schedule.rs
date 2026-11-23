//! When an account syncs by itself: an interval or a cron expression,
//! optionally only within allowed times of day. All times here are local
//! wall-clock times in milliseconds since the epoch, as if they were UTC;
//! the caller converts with the host's time zone.
//!
//! The stored form (the catalog's `accounts.schedule`):
//!
//! ```json
//! {"enabled": true, "every_minutes": 60,
//!  "cron": "30 2 * * *",
//!  "windows": [{"start": "01:00", "end": "06:00"}]}
//! ```
//!
//! `cron` wins over `every_minutes` when both are set. A cron expression
//! has five fields (minute, hour, day of month, month, day of week with 0
//! or 7 for Sunday), each `*`, a number, a range `a-b`, a list `a,b` or a
//! step `*/n` / `a-b/n`. As in cron, when both day fields are restricted a
//! day matching either is a match.

use serde::{Deserialize, Serialize};

use crate::error::{EngineError, Result};

const MINUTE: i64 = 60_000;
const DAY: i64 = 86_400_000;

/// An allowed time of day, `start` to `end` (`HH:MM`); an `end` before the
/// `start` reaches into the next day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Window {
    pub start: String,
    pub end: String,
}

/// An account's schedule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Schedule {
    pub enabled: bool,
    pub every_minutes: Option<u32>,
    pub cron: Option<String>,
    pub windows: Vec<Window>,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            enabled: true,
            every_minutes: Some(60),
            cron: None,
            windows: Vec::new(),
        }
    }
}

fn parse_hm(s: &str) -> Option<i64> {
    let (h, m) = s.trim().split_once(':')?;
    let h: i64 = h.parse().ok()?;
    let m: i64 = m.parse().ok()?;
    ((0..=24).contains(&h) && (0..60).contains(&m) && (h < 24 || m == 0)).then_some(h * 60 + m)
}

impl Schedule {
    pub fn validate(&self) -> Result<()> {
        if let Some(c) = &self.cron {
            Cron::parse(c)?;
        }
        if self.every_minutes == Some(0) {
            return Err(EngineError::Config(
                "every_minutes must be at least 1".into(),
            ));
        }
        for w in &self.windows {
            if parse_hm(&w.start).is_none() || parse_hm(&w.end).is_none() {
                return Err(EngineError::Config(format!(
                    "window {}-{}: times are HH:MM",
                    w.start, w.end
                )));
            }
        }
        Ok(())
    }

    /// Whether a sync may start at local time `t`.
    pub fn allows(&self, t: i64) -> bool {
        if self.windows.is_empty() {
            return true;
        }
        let minute = t.rem_euclid(DAY) / MINUTE;
        self.windows.iter().any(|w| {
            let (Some(s), Some(e)) = (parse_hm(&w.start), parse_hm(&w.end)) else {
                return false;
            };
            if s == e {
                true
            } else if s < e {
                (s..e).contains(&minute)
            } else {
                minute >= s || minute < e
            }
        })
    }

    /// The first time at or after `t` that a window allows (`t` itself
    /// without windows).
    pub fn next_allowed(&self, t: i64) -> i64 {
        if self.allows(t) {
            return t;
        }
        let start = t - t.rem_euclid(MINUTE) + MINUTE;
        (0..2 * 24 * 60)
            .map(|i| start + i * MINUTE)
            .find(|x| self.allows(*x))
            .unwrap_or(t)
    }

    /// When the next scheduled sync is due, given when the last one
    /// started (`None`: never) and the time now. `None` when disabled.
    pub fn next_run(&self, last_start: Option<i64>, now: i64) -> Option<i64> {
        if !self.enabled {
            return None;
        }
        let due = if let Some(c) = &self.cron {
            let cron = Cron::parse(c).ok()?;
            cron.next_after(last_start.unwrap_or(now - MINUTE).max(now - DAY))?
        } else {
            let every = i64::from(self.every_minutes.unwrap_or(60).max(1)) * MINUTE;
            match last_start {
                Some(l) => l + every,
                None => now,
            }
        };
        // A slot missed while nothing ran is due at once.
        Some(self.next_allowed(due))
    }
}

/// A parsed five-field cron expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cron {
    minutes: u64,
    hours: u64,
    days: u64,
    months: u64,
    weekdays: u64,
    days_any: bool,
    weekdays_any: bool,
}

fn parse_field(text: &str, min: u32, max: u32) -> Result<(u64, bool)> {
    let bad = || EngineError::Config(format!("bad cron field {text:?}"));
    let mut bits = 0u64;
    let any = text == "*";
    for item in text.split(',') {
        let (range, step) = match item.split_once('/') {
            Some((r, s)) => (r, s.parse::<u32>().map_err(|_| bad())?),
            None => (item, 1),
        };
        if step == 0 {
            return Err(bad());
        }
        let (lo, hi) = if range == "*" {
            (min, max)
        } else if let Some((a, b)) = range.split_once('-') {
            (a.parse().map_err(|_| bad())?, b.parse().map_err(|_| bad())?)
        } else {
            let v: u32 = range.parse().map_err(|_| bad())?;
            (v, if item.contains('/') { max } else { v })
        };
        if lo < min || hi > max || lo > hi {
            return Err(bad());
        }
        let mut v = lo;
        while v <= hi {
            bits |= 1 << v;
            v += step;
        }
    }
    Ok((bits, any))
}

impl Cron {
    pub fn parse(text: &str) -> Result<Self> {
        let f: Vec<&str> = text.split_whitespace().collect();
        if f.len() != 5 {
            return Err(EngineError::Config(format!(
                "cron {text:?}: five fields are needed"
            )));
        }
        let (minutes, _) = parse_field(f[0], 0, 59)?;
        let (hours, _) = parse_field(f[1], 0, 23)?;
        let (days, days_any) = parse_field(f[2], 1, 31)?;
        let (months, _) = parse_field(f[3], 1, 12)?;
        let (mut weekdays, weekdays_any) = parse_field(f[4], 0, 7)?;
        if weekdays & (1 << 7) != 0 {
            weekdays |= 1;
        }
        Ok(Self {
            minutes,
            hours,
            days,
            months,
            weekdays,
            days_any,
            weekdays_any,
        })
    }

    fn day_matches(&self, days: i64) -> bool {
        let (_, m, d) = icv_catalog::time::civil_from_days(days);
        if self.months & (1 << m) == 0 {
            return false;
        }
        // 1970-01-01 was a Thursday.
        let wd = (days + 4).rem_euclid(7);
        let dom = self.days & (1 << d) != 0;
        let dow = self.weekdays & (1 << wd) != 0;
        match (self.days_any, self.weekdays_any) {
            (true, true) => true,
            (true, false) => dow,
            (false, true) => dom,
            (false, false) => dom || dow,
        }
    }

    /// The first matching minute strictly after `t`.
    pub fn next_after(&self, t: i64) -> Option<i64> {
        let mut x = t - t.rem_euclid(MINUTE) + MINUTE;
        let limit = x + 4 * 366 * DAY;
        while x < limit {
            let days = x.div_euclid(DAY);
            if !self.day_matches(days) {
                x = (days + 1) * DAY;
                continue;
            }
            let minute_of_day = x.rem_euclid(DAY) / MINUTE;
            let (h, m) = (minute_of_day / 60, minute_of_day % 60);
            if self.hours & (1 << h) == 0 {
                x = days * DAY + (h + 1) * 60 * MINUTE;
                continue;
            }
            if self.minutes & (1 << m) == 0 {
                x += MINUTE;
                continue;
            }
            return Some(x);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(y: i32, mo: u32, d: u32, h: i64, mi: i64) -> i64 {
        icv_catalog::time::days_from_civil(y, mo, d) * DAY + h * 3_600_000 + mi * MINUTE
    }

    #[test]
    fn intervals() {
        let s = Schedule::default();
        let now = at(2026, 1, 1, 12, 0);
        assert_eq!(s.next_run(None, now), Some(now));
        assert_eq!(
            s.next_run(Some(now - 10 * MINUTE), now),
            Some(now + 50 * MINUTE)
        );
        let off = Schedule {
            enabled: false,
            ..Schedule::default()
        };
        assert_eq!(off.next_run(None, now), None);
    }

    #[test]
    fn windows_postpone() {
        let s = Schedule {
            windows: vec![Window {
                start: "23:00".into(),
                end: "05:30".into(),
            }],
            ..Schedule::default()
        };
        s.validate().unwrap();
        assert!(s.allows(at(2026, 1, 1, 23, 30)));
        assert!(s.allows(at(2026, 1, 2, 5, 29)));
        assert!(!s.allows(at(2026, 1, 2, 5, 30)));
        assert_eq!(
            s.next_run(None, at(2026, 1, 2, 12, 0)),
            Some(at(2026, 1, 2, 23, 0))
        );
        let bad = Schedule {
            windows: vec![Window {
                start: "25:00".into(),
                end: "1".into(),
            }],
            ..Schedule::default()
        };
        assert!(bad.validate().is_err());
    }

    #[test]
    fn cron_expressions() {
        let c = Cron::parse("30 2 * * *").unwrap();
        assert_eq!(
            c.next_after(at(2026, 3, 1, 2, 30)),
            Some(at(2026, 3, 2, 2, 30))
        );
        assert_eq!(
            c.next_after(at(2026, 3, 1, 1, 0)),
            Some(at(2026, 3, 1, 2, 30))
        );
        // Every 15 minutes during office hours on weekdays.
        let c = Cron::parse("*/15 9-17 * * 1-5").unwrap();
        // 2026-03-07 is a Saturday.
        assert_eq!(
            c.next_after(at(2026, 3, 7, 10, 0)),
            Some(at(2026, 3, 9, 9, 0))
        );
        assert_eq!(
            c.next_after(at(2026, 3, 9, 9, 0)),
            Some(at(2026, 3, 9, 9, 15))
        );
        // Sundays as 7, and the first of the month or a Sunday.
        let c = Cron::parse("0 0 1 * 7").unwrap();
        assert_eq!(
            c.next_after(at(2026, 3, 2, 0, 0)),
            Some(at(2026, 3, 8, 0, 0))
        );
        for bad in [
            "",
            "* * * *",
            "60 * * * *",
            "* * 0 * *",
            "*/0 * * * *",
            "a * * * *",
        ] {
            assert!(Cron::parse(bad).is_err(), "{bad}");
        }
        let s = Schedule {
            cron: Some("0 3 * * *".into()),
            ..Schedule::default()
        };
        assert_eq!(
            s.next_run(Some(at(2026, 3, 1, 3, 0)), at(2026, 3, 1, 9, 0)),
            Some(at(2026, 3, 2, 3, 0))
        );
    }
}
