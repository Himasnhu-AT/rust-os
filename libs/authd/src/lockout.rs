//! Failed-login backoff: a per-name state machine plus a bounded table of them.
//!
//! The first `free_attempts` consecutive failures cost nothing; each further failure locks the name
//! for base, 2*base, 4*base, ... up to max. While locked, attempts are refused without being
//! checked (and without extending the lock), so guessing during a lock gains nothing. A success
//! resets the count. Time is a caller-supplied millisecond counter; it is only compared, never
//! assumed to start at zero, and a clock that steps backwards cannot shorten a lock.

use alloc::{collections::BTreeMap, string::String};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Policy {
    pub free_attempts: u32,
    pub base_delay_ms: u64,
    pub max_delay_ms: u64,
    /// Names tracked at once (bounds memory against someone trying endless made-up names).
    pub max_tracked: usize,
}

impl Policy {
    pub const DEFAULT: Policy = Policy {
        free_attempts: 3,
        base_delay_ms: 1_000,
        max_delay_ms: 15 * 60 * 1_000,
        max_tracked: 256,
    };
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct State {
    failures: u32,
    locked_until: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Locked {
    pub retry_after_ms: u64,
}

impl State {
    pub fn failures(&self) -> u32 {
        self.failures
    }

    pub fn check(&self, now: u64) -> Result<(), Locked> {
        if now < self.locked_until {
            Err(Locked {
                retry_after_ms: self.locked_until - now,
            })
        } else {
            Ok(())
        }
    }

    /// Records a failed attempt made at now (callers must have passed check() first).
    pub fn record_failure(&mut self, now: u64, p: &Policy) {
        self.failures = self.failures.saturating_add(1);
        if self.failures > p.free_attempts {
            let shift = (self.failures - p.free_attempts - 1).min(40);
            let delay = p
                .base_delay_ms
                .saturating_mul(1u64 << shift)
                .min(p.max_delay_ms);
            self.locked_until = now.saturating_add(delay);
        }
    }

    pub fn record_success(&mut self) {
        *self = State::default();
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TableFull;

#[derive(Debug, Default)]
pub struct Table {
    map: BTreeMap<String, State>,
}

impl Table {
    pub fn new() -> Table {
        Table::default()
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn state(&self, name: &str) -> State {
        self.map.get(name).copied().unwrap_or_default()
    }

    pub fn check(&self, name: &str, now: u64) -> Result<(), Locked> {
        self.state(name).check(now)
    }

    pub fn record_failure(&mut self, name: &str, now: u64, p: &Policy) -> Result<(), TableFull> {
        if !self.map.contains_key(name) && self.map.len() >= p.max_tracked {
            // make room by forgetting names that are not locked right now (they lose their failure
            // count); locked names are never evicted, so a lock cannot be flushed by name flooding
            self.map.retain(|_, s| s.check(now).is_err());
            if self.map.len() >= p.max_tracked {
                return Err(TableFull);
            }
        }
        self.map
            .entry(String::from(name))
            .or_default()
            .record_failure(now, p);
        Ok(())
    }

    pub fn record_success(&mut self, name: &str) {
        self.map.remove(name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: Policy = Policy {
        free_attempts: 3,
        base_delay_ms: 1000,
        max_delay_ms: 8000,
        max_tracked: 4,
    };

    #[test]
    fn free_attempts_then_exponential_backoff_to_cap() {
        let mut s = State::default();
        let mut now = 10_000u64;
        for _ in 0..3 {
            assert!(s.check(now).is_ok());
            s.record_failure(now, &P);
            assert!(s.check(now).is_ok(), "free attempts do not lock");
        }
        let mut want = [1000, 2000, 4000, 8000, 8000, 8000].into_iter();
        for _ in 0..6 {
            s.record_failure(now, &P);
            let d = want.next().unwrap();
            assert_eq!(s.check(now), Err(Locked { retry_after_ms: d }));
            assert_eq!(s.check(now + d - 1), Err(Locked { retry_after_ms: 1 }));
            assert!(s.check(now + d).is_ok());
            now += d;
        }
    }

    #[test]
    fn success_resets() {
        let mut s = State::default();
        for _ in 0..5 {
            s.record_failure(0, &P);
        }
        assert!(s.check(0).is_err());
        s.record_success();
        assert_eq!(s, State::default());
        assert!(s.check(0).is_ok());
    }

    #[test]
    fn zero_free_attempts_locks_immediately() {
        let p = Policy {
            free_attempts: 0,
            ..P
        };
        let mut s = State::default();
        s.record_failure(5, &p);
        assert_eq!(
            s.check(5),
            Err(Locked {
                retry_after_ms: 1000
            })
        );
    }

    #[test]
    fn no_overflow_with_huge_counts_and_times() {
        let mut s = State::default();
        for _ in 0..200 {
            s.record_failure(u64::MAX - 10, &P);
        }
        assert!(s.check(u64::MAX - 10).is_err());
        let p = Policy {
            max_delay_ms: u64::MAX,
            ..P
        };
        let mut s = State::default();
        for _ in 0..200 {
            s.record_failure(1, &p);
        }
        assert!(s.check(2).is_err());
    }

    #[test]
    fn clock_stepping_back_does_not_unlock() {
        let mut s = State::default();
        for _ in 0..4 {
            s.record_failure(100_000, &P);
        }
        assert!(s.check(50_000).is_err());
        assert_eq!(
            s.check(0),
            Err(Locked {
                retry_after_ms: 101_000
            })
        );
    }

    #[test]
    fn table_tracks_names_independently() {
        let mut t = Table::new();
        for _ in 0..4 {
            t.record_failure("alice", 0, &P).unwrap();
        }
        assert!(t.check("alice", 0).is_err());
        assert!(t.check("bob", 0).is_ok());
        t.record_success("alice");
        assert!(t.check("alice", 0).is_ok());
        assert!(t.is_empty());
    }

    #[test]
    fn table_is_bounded_and_never_evicts_locked_names() {
        let mut t = Table::new();
        for n in ["a", "b"] {
            for _ in 0..4 {
                t.record_failure(n, 0, &P).unwrap(); // locked until 1000
            }
        }
        t.record_failure("c", 0, &P).unwrap(); // one failure: not locked
        t.record_failure("d", 0, &P).unwrap();
        assert_eq!(t.len(), 4);
        // full: a new name evicts unlocked c and d, locked a and b stay
        t.record_failure("e", 0, &P).unwrap();
        assert!(t.check("a", 0).is_err() && t.check("b", 0).is_err());
        assert_eq!(t.state("c").failures(), 0);
        assert_eq!(t.len(), 3);
        // all slots locked: a new name is refused
        let mut t2 = Table::new();
        for n in ["a", "b", "c", "d"] {
            for _ in 0..4 {
                t2.record_failure(n, 0, &P).unwrap();
            }
        }
        assert_eq!(t2.record_failure("z", 0, &P), Err(TableFull));
        // once the locks expire there is room again
        assert!(t2.record_failure("z", 5_000, &P).is_ok());
    }
}
