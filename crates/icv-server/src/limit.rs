//! In-memory attempt limits (sign-in, setup code, second factor).
//!
//! A [`Limiter`] counts events per key in a fixed window; after `max`
//! events the key is locked for `lock`. The table is bounded: when full,
//! expired entries go first, then the oldest. Keys for IPv6 clients are
//! their /64 network, so one client cannot spread over many addresses.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy)]
struct Entry {
    count: u32,
    started: Instant,
    locked_until: Option<Instant>,
}

/// A bounded table of counters.
#[derive(Debug)]
pub struct Limiter {
    max: u32,
    window: Duration,
    lock: Duration,
    cap: usize,
    entries: Mutex<HashMap<String, Entry>>,
    clock: icv_catalog::time::Clock,
}

impl Limiter {
    /// After `max` events within `window`, the key is locked for `lock`.
    pub fn new(max: u32, window: Duration, lock: Duration, cap: usize) -> Self {
        Self {
            max: max.max(1),
            window,
            lock,
            cap: cap.max(16),
            entries: Mutex::new(HashMap::new()),
            clock: icv_catalog::time::Clock::system(),
        }
    }

    /// The same limiter, timed by `clock`.
    pub fn clocked(mut self, clock: icv_catalog::time::Clock) -> Self {
        self.clock = clock;
        self
    }

    fn table(&self) -> std::sync::MutexGuard<'_, HashMap<String, Entry>> {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// `Err(seconds)` while the key is locked.
    pub fn check(&self, key: &str) -> Result<(), u64> {
        self.check_at(key, self.clock.instant())
    }

    fn check_at(&self, key: &str, now: Instant) -> Result<(), u64> {
        match self.table().get(key).and_then(|e| e.locked_until) {
            Some(until) if until > now => Err(secs(until - now)),
            _ => Ok(()),
        }
    }

    /// Counts an event. `Ok(events left before the lock)`, or
    /// `Err(seconds)` when the key is (now) locked.
    pub fn hit(&self, key: &str) -> Result<u32, u64> {
        self.hit_at(key, self.clock.instant())
    }

    fn hit_at(&self, key: &str, now: Instant) -> Result<u32, u64> {
        let mut t = self.table();
        if !t.contains_key(key) && t.len() >= self.cap {
            self.evict(&mut t, now);
        }
        let e = t.entry(key.to_owned()).or_insert(Entry {
            count: 0,
            started: now,
            locked_until: None,
        });
        if let Some(until) = e.locked_until {
            if until > now {
                return Err(secs(until - now));
            }
            *e = Entry {
                count: 0,
                started: now,
                locked_until: None,
            };
        }
        if now.duration_since(e.started) > self.window {
            e.count = 0;
            e.started = now;
        }
        e.count += 1;
        if e.count >= self.max {
            let until = now + self.lock;
            e.locked_until = Some(until);
            return Err(secs(self.lock));
        }
        Ok(self.max - e.count)
    }

    /// Forgets a key (after a success).
    pub fn clear(&self, key: &str) {
        self.table().remove(key);
    }

    fn evict(&self, t: &mut HashMap<String, Entry>, now: Instant) {
        let window = self.window;
        t.retain(|_, e| match e.locked_until {
            Some(until) => until > now,
            None => now.duration_since(e.started) <= window,
        });
        while t.len() >= self.cap {
            let Some(oldest) = t
                .iter()
                .min_by_key(|(_, e)| e.started)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            t.remove(&oldest);
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.table().len()
    }
}

fn secs(d: Duration) -> u64 {
    d.as_secs() + u64::from(d.subsec_nanos() > 0)
}

/// The key for a client address: the address, or its /64 for IPv6.
pub fn ip_key(ip: IpAddr) -> String {
    match ip {
        IpAddr::V4(v4) => v4.to_string(),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => v4.to_string(),
            None => {
                let s = v6.segments();
                format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locks_after_max_and_unlocks_later() {
        let l = Limiter::new(3, Duration::from_secs(60), Duration::from_secs(30), 100);
        let t0 = Instant::now();
        assert_eq!(l.hit_at("a", t0), Ok(2));
        assert_eq!(l.hit_at("a", t0), Ok(1));
        assert_eq!(l.hit_at("a", t0), Err(30));
        assert_eq!(l.check_at("a", t0 + Duration::from_secs(10)), Err(20));
        assert!(l.check_at("b", t0).is_ok());
        assert!(l.check_at("a", t0 + Duration::from_secs(31)).is_ok());
        assert!(l.hit_at("a", t0 + Duration::from_secs(31)).is_ok());
        // A window that ran out starts over.
        assert!(l.hit_at("c", t0).is_ok());
        assert!(l.hit_at("c", t0).is_ok());
        assert!(l.hit_at("c", t0 + Duration::from_secs(61)).is_ok());
        l.clear("c");
        assert!(l.check_at("c", t0).is_ok());
    }

    #[test]
    fn the_table_stays_bounded() {
        let l = Limiter::new(5, Duration::from_secs(60), Duration::from_secs(60), 16);
        let t0 = Instant::now();
        for i in 0..1000 {
            let _ = l.hit_at(&format!("k{i}"), t0 + Duration::from_millis(i));
        }
        assert!(l.len() <= 16);
    }

    #[test]
    fn ipv6_clients_share_their_network() {
        let a: IpAddr = "2001:db8:1:2:3:4:5:6".parse().unwrap();
        let b: IpAddr = "2001:db8:1:2:ffff::1".parse().unwrap();
        assert_eq!(ip_key(a), ip_key(b));
        let m: IpAddr = "::ffff:192.0.2.1".parse().unwrap();
        assert_eq!(ip_key(m), "192.0.2.1");
    }
}
