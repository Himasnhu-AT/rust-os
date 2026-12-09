//! Run-queue policy: three priority classes with aging, kills first.
//!
//! The scheduler keeps one locked queue for all CPUs and asks [pick] which ready thread a CPU runs
//! next. The rules:
//! - a killed thread goes before everything (it only has to unwind and exit, which frees its memory);
//! - otherwise the class decides: [Class::System] before [Class::Interactive] before
//!   [Class::Background];
//! - within a class, the thread that has been ready longest goes first (round-robin);
//! - aging: a thread that has waited for its class's [Class::aging_ticks] or more is treated as System
//!   class, so no thread can wait longer than that bound plus the queue of equally old threads ahead
//!   of it, however many higher-class threads are runnable. Strict priority without this would let a
//!   spinning system process starve every session process. The bound is short for Interactive (one
//!   tick: a System thread only wins against an Interactive thread that became ready in the same
//!   tick, so CPU-bound work is shared almost evenly) and longer for Background (CPU hogs wait behind
//!   everything that has not waited long, but never starve).
//! - a user thread that keeps using its whole time slice without ever blocking is demoted from
//!   Interactive to Background after [DEMOTE_AFTER_SLICES] slices and promoted back when it blocks:
//!   interactive work (which blocks on input) stays ahead of CPU hogs.
use sandbox::Class as Privilege;

/// Ticks an Interactive thread waits before it competes as System class.
pub const INTERACTIVE_AGING_TICKS: u64 = 1;
/// Ticks a Background thread waits before it competes as System class.
pub const BACKGROUND_AGING_TICKS: u64 = 4;
/// Whole time slices in a row after which an Interactive thread becomes Background.
pub const DEMOTE_AFTER_SLICES: u32 = 3;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Class {
    System = 0,
    Interactive = 1,
    Background = 2,
}

impl Class {
    /// The base class of a process from its sandbox privilege class (kernel threads and system
    /// processes are System; sessions and apps are Interactive; helpers are Background).
    pub fn of_privilege(p: Privilege) -> Class {
        match p {
            Privilege::System => Class::System,
            Privilege::Session | Privilege::App => Class::Interactive,
            Privilege::Helper => Class::Background,
        }
    }

    /// Ticks a ready thread of this class waits before it competes as System class.
    pub fn aging_ticks(self) -> u64 {
        match self {
            Class::System => 0,
            Class::Interactive => INTERACTIVE_AGING_TICKS,
            Class::Background => BACKGROUND_AGING_TICKS,
        }
    }

    /// The class a thread runs in now: System is never demoted; an Interactive thread that used
    /// `full_slices` whole time slices in a row since it last blocked runs as Background.
    pub fn effective(self, full_slices: u32) -> Class {
        match self {
            Class::Interactive if full_slices >= DEMOTE_AFTER_SLICES => Class::Background,
            c => c,
        }
    }
}

/// What the policy needs to know about one ready thread.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Candidate {
    pub killed: bool,
    pub class: Class,
    /// Tick at which the thread became ready.
    pub ready_since: u64,
}

/// Sort key: smaller runs first.
fn key(c: &Candidate, now: u64) -> (u8, u8, u64) {
    let waited = now.saturating_sub(c.ready_since);
    let class = if waited >= c.class.aging_ticks() {
        Class::System
    } else {
        c.class
    };
    (u8::from(!c.killed), class as u8, c.ready_since)
}

/// The key of the thread to run next out of `(key, candidate)` pairs, or None when there is none.
/// Ties go to the earlier pair.
pub fn pick<K: Copy>(cands: impl IntoIterator<Item = (K, Candidate)>, now: u64) -> Option<K> {
    let mut best: Option<(K, (u8, u8, u64))> = None;
    for (id, c) in cands {
        let k = key(&c, now);
        if best.is_none_or(|(_, bk)| k < bk) {
            best = Some((id, k));
        }
    }
    best.map(|(id, _)| id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(class: Class, since: u64) -> Candidate {
        Candidate {
            killed: false,
            class,
            ready_since: since,
        }
    }

    /// Position of the pick in a slice of candidates.
    fn pick<const N: usize>(q: [Candidate; N], now: u64) -> Option<usize> {
        super::pick(q.into_iter().enumerate(), now)
    }

    #[test]
    fn empty_queue() {
        assert_eq!(pick([], 0), None);
    }

    #[test]
    fn class_order() {
        let q = [
            c(Class::Background, 5),
            c(Class::Interactive, 5),
            c(Class::System, 5),
        ];
        assert_eq!(pick(q, 5), Some(2));
        assert_eq!(pick([q[0], q[1]], 5), Some(1));
    }

    #[test]
    fn round_robin_within_a_class() {
        let q = [c(Class::Interactive, 7), c(Class::Interactive, 3)];
        assert_eq!(pick(q, 8), Some(1));
        // equal waiting time: the earlier candidate
        let q = [c(Class::Interactive, 3), c(Class::Interactive, 3)];
        assert_eq!(pick(q, 4), Some(0));
    }

    #[test]
    fn killed_before_everything() {
        let mut k = c(Class::Background, 9);
        k.killed = true;
        let q = [c(Class::System, 0), k];
        assert_eq!(pick(q, 9), Some(1));
        // two killed ones: the longer waiting first
        let mut k2 = c(Class::System, 1);
        k2.killed = true;
        assert_eq!(pick([k, k2], 9), Some(1));
    }

    #[test]
    fn aging_lets_a_starved_thread_through() {
        let old = c(Class::Background, 0);
        let just_before = BACKGROUND_AGING_TICKS - 1;
        assert_eq!(
            pick([old, c(Class::System, just_before)], just_before),
            Some(1)
        );
        assert_eq!(
            pick(
                [old, c(Class::System, BACKGROUND_AGING_TICKS)],
                BACKGROUND_AGING_TICKS
            ),
            Some(0)
        );
        // an Interactive thread beats a System thread once it has waited its (short) bound
        let i = c(Class::Interactive, 0);
        assert_eq!(pick([i, c(Class::System, 0)], 0), Some(1));
        assert_eq!(
            pick(
                [i, c(Class::System, INTERACTIVE_AGING_TICKS)],
                INTERACTIVE_AGING_TICKS
            ),
            Some(0)
        );
        // an Interactive thread goes before a Background one that has not aged
        assert_eq!(
            pick([c(Class::Background, 0), c(Class::Interactive, 0)], 0),
            Some(1)
        );
    }

    /// Simulates one CPU with one system thread that is always ready again and a background
    /// thread: the background thread must get the CPU within a bounded number of slices.
    #[test]
    fn background_thread_is_not_starved() {
        let mut sys_since = 0;
        let mut bg_since = 0;
        let mut bg_waited_max = 0;
        let mut bg_runs = 0;
        for now in 0..1000u64 {
            let q = [c(Class::System, sys_since), c(Class::Background, bg_since)];
            match pick(q, now).unwrap() {
                0 => sys_since = now + 1,
                _ => {
                    bg_waited_max = bg_waited_max.max(now - bg_since);
                    bg_runs += 1;
                    bg_since = now + 1;
                }
            }
        }
        assert!(bg_runs > 50, "background thread ran only {bg_runs} slices");
        assert!(
            bg_waited_max <= BACKGROUND_AGING_TICKS + 1,
            "background thread waited {bg_waited_max} ticks"
        );
    }

    #[test]
    fn demotion_and_promotion() {
        assert_eq!(Class::Interactive.effective(0), Class::Interactive);
        assert_eq!(
            Class::Interactive.effective(DEMOTE_AFTER_SLICES - 1),
            Class::Interactive
        );
        assert_eq!(
            Class::Interactive.effective(DEMOTE_AFTER_SLICES),
            Class::Background
        );
        assert_eq!(Class::System.effective(1000), Class::System);
        assert_eq!(Class::Background.effective(0), Class::Background);
    }

    #[test]
    fn privilege_mapping() {
        assert_eq!(Class::of_privilege(Privilege::System), Class::System);
        assert_eq!(Class::of_privilege(Privilege::Session), Class::Interactive);
        assert_eq!(Class::of_privilege(Privilege::App), Class::Interactive);
        assert_eq!(Class::of_privilege(Privilege::Helper), Class::Background);
    }
}
