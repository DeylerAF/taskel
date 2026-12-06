//! The login limiter (milestone M1, rules: Login). It is in memory, inside `AppState`, and keyed by e-mail address (a
//! password change keys its check of the current password by account, see `domain::auth`). It counts attempts per key:
//! once a key has the maximum in the window, further attempts for it are refused until the oldest counted attempt leaves
//! the window.
//!
//! An attempt is counted when it starts, not when it fails. The check and the count are one step under the lock, so
//! attempts that overlap cannot all pass the check before any of them is counted. A successful attempt clears the count
//! of its key ([`LoginLimiter::reset`]). Refused attempts are not counted, so they do not extend the lock. The clock is
//! passed in, so the window is tested without sleeping.

use std::{
    collections::{HashMap, VecDeque},
    sync::{Mutex, MutexGuard, PoisonError},
};

use chrono::{DateTime, Duration, Utc};

/// Attempts allowed in one window before the key is refused.
pub const MAX_FAILURES: usize = 5;

/// Length of the window in minutes.
pub const WINDOW_MINUTES: i64 = 15;

/// Most keys tracked at once. A full table refuses a new key instead of dropping a counted one: a flood of other
/// addresses must not be able to reset the count of the address under attack.
pub const MAX_TRACKED: usize = 100_000;

/// Above this many tracked keys, the entries whose window has passed are dropped.
const SWEEP_AT: usize = 1024;

/// Seconds a new key is told to wait while the table is full of other keys.
const FULL_RETRY_SECS: u64 = 60;

/// What the lock protects.
#[derive(Default)]
struct Table {
    /// The attempts of each key that are still in its window, oldest first.
    attempts: HashMap<String, VecDeque<DateTime<Utc>>>,
    /// When the table was last swept. A sweep visits every key, so it runs at most once a second.
    swept_at: Option<DateTime<Utc>>,
}

/// Counts the attempts per key.
pub struct LoginLimiter {
    max_failures: usize,
    window: Duration,
    max_tracked: usize,
    /// When the table is full, a new key takes the place of the key whose newest attempt is the oldest, instead of being refused
    /// (see [`LoginLimiter::evicting_least_recent`]).
    evict_least_recent: bool,
    table: Mutex<Table>,
}

impl Default for LoginLimiter {
    /// Five attempts in fifteen minutes, as SPEC milestone M1 requires, for at most [`MAX_TRACKED`] keys.
    fn default() -> Self {
        Self::with_limits(MAX_FAILURES, Duration::minutes(WINDOW_MINUTES), MAX_TRACKED)
    }
}

impl LoginLimiter {
    /// A limiter that refuses a key after `max_failures` attempts within `window`, and tracks at most `max_tracked` keys.
    pub fn with_limits(max_failures: usize, window: Duration, max_tracked: usize) -> Self {
        Self {
            max_failures,
            window,
            max_tracked,
            evict_least_recent: false,
            table: Mutex::new(Table::default()),
        }
    }

    /// The same limiter, for keys that one flood of other keys must not keep out (milestone M5, review finding 4): when the table is
    /// full, a new key takes the place of the key whose newest attempt is the oldest, so a new client is not refused for a minute
    /// because of other keys. The price is that a flood of new keys can push out a key that was counted, which then starts again
    /// from zero. The login limiter does not do this, because its counted address must not be reset by a flood.
    #[must_use]
    pub fn evicting_least_recent(mut self) -> Self {
        self.evict_least_recent = true;
        self
    }

    /// Starts an attempt for `key` and counts it. `Ok` lets the attempt run. `Err` carries the whole seconds (at least
    /// one) until the key may try again: the time until its oldest counted attempt leaves the window or, when the table
    /// is full of other keys, a short fixed wait. Call [`LoginLimiter::reset`] when the attempt succeeds.
    pub fn begin_attempt(&self, key: &str, now: DateTime<Utc>) -> Result<(), u64> {
        let window = self.window;
        let mut table = self.lock();
        if table.attempts.len() >= SWEEP_AT {
            sweep(&mut table, now, window);
        }
        if !table.attempts.contains_key(key) && table.attempts.len() >= self.max_tracked {
            sweep(&mut table, now, window);
            if table.attempts.len() >= self.max_tracked {
                if !self.evict_least_recent {
                    return Err(FULL_RETRY_SECS);
                }
                evict_least_recent(&mut table);
            }
        }

        let attempts = table.attempts.entry(key.to_owned()).or_default();
        prune(attempts, now, window);
        if attempts.len() < self.max_failures {
            attempts.push_back(now);
            return Ok(());
        }
        let until = attempts
            .front()
            .map_or(window, |oldest| *oldest + window - now);
        if attempts.is_empty() {
            table.attempts.remove(key);
        }
        Err(whole_seconds_at_least_one(until))
    }

    /// The attempts `key` may still start in its window. Nothing is counted. The assistant tells a user what remains of the hourly
    /// limit of its messages with it (milestone M6-A).
    pub fn remaining(&self, key: &str, now: DateTime<Utc>) -> usize {
        let window = self.window;
        let mut table = self.lock();
        let (left, empty) = match table.attempts.get_mut(key) {
            Some(attempts) => {
                prune(attempts, now, window);
                (
                    self.max_failures.saturating_sub(attempts.len()),
                    attempts.is_empty(),
                )
            }
            None => (self.max_failures, false),
        };
        if empty {
            table.attempts.remove(key);
        }
        left
    }

    /// Forgets the attempts of `key`, after a successful attempt.
    pub fn reset(&self, key: &str) {
        self.lock().attempts.remove(key);
    }

    fn lock(&self) -> MutexGuard<'_, Table> {
        // A panic while the lock was held cannot leave the counters in a state that matters more than the lock, so a
        // poisoned lock is used as it is.
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[cfg(test)]
    fn tracked(&self) -> usize {
        self.lock().attempts.len()
    }
}

/// Drops the keys whose attempts have all left the window. It runs at most once a second: a flood of distinct keys keeps
/// the table full, and a sweep on every attempt would visit all of it each time.
fn sweep(table: &mut Table, now: DateTime<Utc>, window: Duration) {
    if table
        .swept_at
        .is_some_and(|last| now - last < Duration::seconds(1))
    {
        return;
    }
    table.swept_at = Some(now);
    table.attempts.retain(|_, attempts| {
        prune(attempts, now, window);
        !attempts.is_empty()
    });
}

/// Drops the key whose newest attempt is the oldest, so that a new key can be tracked in a full table. A key without attempts goes
/// first.
fn evict_least_recent(table: &mut Table) {
    let least_recent = table
        .attempts
        .iter()
        .min_by_key(|(_, attempts)| attempts.back().copied())
        .map(|(key, _)| key.clone());
    if let Some(key) = least_recent {
        table.attempts.remove(&key);
    }
}

/// Drops the attempts whose window has passed. The deque is in order, so the oldest attempts are at the front.
fn prune(recent: &mut VecDeque<DateTime<Utc>>, now: DateTime<Utc>, window: Duration) {
    while recent.front().is_some_and(|oldest| *oldest + window <= now) {
        recent.pop_front();
    }
}

fn whole_seconds_at_least_one(remaining: Duration) -> u64 {
    let millis = remaining.num_milliseconds().max(0);
    let seconds = u64::try_from((millis + 999) / 1000).unwrap_or(0);
    seconds.max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(minutes: i64) -> DateTime<Utc> {
        DateTime::<Utc>::from_timestamp(1_800_000_000, 0).expect("a valid instant")
            + Duration::minutes(minutes)
    }

    /// Starts an attempt for `key` that is allowed, so it is counted.
    fn attempt(limiter: &LoginLimiter, key: &str, now: DateTime<Utc>) {
        limiter
            .begin_attempt(key, now)
            .expect("the attempt is allowed");
    }

    #[test]
    fn an_address_may_start_the_maximum_of_attempts_in_a_window() {
        let limiter = LoginLimiter::default();

        for minute in 0..5 {
            attempt(&limiter, "ana@acme.test", at(minute));
        }

        assert!(limiter.begin_attempt("ana@acme.test", at(5)).is_err());
    }

    #[test]
    fn attempts_are_counted_when_they_start_not_when_they_fail() {
        // Attempts that overlap all start before any of them has an outcome. The sixth must still be refused.
        let limiter = LoginLimiter::default();
        for _ in 0..5 {
            attempt(&limiter, "ana@acme.test", at(0));
        }

        assert_eq!(limiter.begin_attempt("ana@acme.test", at(0)), Err(15 * 60));
    }

    #[test]
    fn the_retry_time_counts_down_to_the_oldest_attempt_leaving_the_window() {
        let limiter = LoginLimiter::default();
        for minute in 0..5 {
            attempt(&limiter, "ana@acme.test", at(minute));
        }

        // The oldest attempt was at minute 0 and leaves the window at minute 15.
        assert_eq!(limiter.begin_attempt("ana@acme.test", at(5)), Err(10 * 60));
        assert_eq!(limiter.begin_attempt("ana@acme.test", at(14)), Err(60));
    }

    #[test]
    fn the_lock_lifts_once_the_window_passes() {
        let limiter = LoginLimiter::default();
        for minute in 0..5 {
            attempt(&limiter, "ana@acme.test", at(minute));
        }

        // The first attempt left the window, so one new attempt fits and brings the count back to the maximum.
        attempt(&limiter, "ana@acme.test", at(15));
        assert!(limiter.begin_attempt("ana@acme.test", at(15)).is_err());
    }

    #[test]
    fn a_refused_attempt_does_not_extend_the_lock() {
        let limiter = LoginLimiter::default();
        for minute in 0..5 {
            attempt(&limiter, "ana@acme.test", at(minute));
        }

        // Refused attempts in between are not counted, so the lift time stays at minute 15.
        assert!(limiter.begin_attempt("ana@acme.test", at(10)).is_err());
        assert!(limiter.begin_attempt("ana@acme.test", at(12)).is_err());

        assert!(limiter.begin_attempt("ana@acme.test", at(15)).is_ok());
    }

    #[test]
    fn addresses_are_limited_separately() {
        let limiter = LoginLimiter::default();
        for minute in 0..5 {
            attempt(&limiter, "ana@acme.test", at(minute));
        }

        assert!(limiter.begin_attempt("beto@acme.test", at(5)).is_ok());
    }

    #[test]
    fn a_successful_attempt_forgets_the_earlier_ones() {
        let limiter = LoginLimiter::default();
        for minute in 0..4 {
            attempt(&limiter, "ana@acme.test", at(minute));
        }

        limiter.reset("ana@acme.test");
        for minute in 4..8 {
            attempt(&limiter, "ana@acme.test", at(minute));
        }
        // The count started again from zero: four attempts are counted, so one more still fits.
        assert!(limiter.begin_attempt("ana@acme.test", at(8)).is_ok());
        assert!(limiter.begin_attempt("ana@acme.test", at(8)).is_err());
    }

    #[test]
    fn stale_addresses_are_dropped_from_memory() {
        let limiter = LoginLimiter::default();
        for index in 0..=SWEEP_AT {
            attempt(&limiter, &format!("guess{index}@acme.test"), at(0));
        }
        assert_eq!(limiter.tracked(), SWEEP_AT + 1);

        // Every attempt above is older than the window now, so the next attempt sweeps them all.
        attempt(&limiter, "ana@acme.test", at(20));

        assert_eq!(limiter.tracked(), 1);
    }

    #[test]
    fn a_full_table_refuses_new_keys_but_still_counts_the_tracked_ones() {
        let limiter = LoginLimiter::with_limits(MAX_FAILURES, Duration::minutes(WINDOW_MINUTES), 3);
        for key in ["a@acme.test", "b@acme.test", "c@acme.test"] {
            attempt(&limiter, key, at(0));
        }

        assert_eq!(
            limiter.begin_attempt("d@acme.test", at(0)),
            Err(FULL_RETRY_SECS)
        );
        // A key that is already tracked is not refused because the table is full.
        attempt(&limiter, "a@acme.test", at(0));
        assert_eq!(limiter.tracked(), 3);

        // Once their windows have passed, the table has room again.
        attempt(&limiter, "d@acme.test", at(20));
        assert_eq!(limiter.tracked(), 1);
    }

    #[test]
    fn a_full_evicting_table_forgets_its_least_recent_key_for_a_new_one() {
        // The OAuth client limits evict instead of refusing (milestone M5, review finding 4): a new key is tracked at once, and the
        // key whose newest attempt is oldest is the one that starts again.
        let limiter = LoginLimiter::with_limits(MAX_FAILURES, Duration::minutes(WINDOW_MINUTES), 3)
            .evicting_least_recent();
        attempt(&limiter, "a@acme.test", at(0));
        attempt(&limiter, "b@acme.test", at(1));
        attempt(&limiter, "c@acme.test", at(2));
        attempt(&limiter, "a@acme.test", at(3));

        attempt(&limiter, "d@acme.test", at(4));

        assert_eq!(
            limiter.tracked(),
            3,
            "the table never holds more than its maximum"
        );
        assert_eq!(
            limiter.remaining("b@acme.test", at(4)),
            MAX_FAILURES,
            "b was the least recent key and starts again from zero"
        );
        assert_eq!(
            limiter.remaining("a@acme.test", at(4)),
            MAX_FAILURES - 2,
            "a was used recently and keeps its count"
        );
    }

    #[test]
    fn the_retry_time_is_never_below_one_second() {
        assert_eq!(whole_seconds_at_least_one(Duration::milliseconds(1)), 1);
        assert_eq!(whole_seconds_at_least_one(Duration::milliseconds(1001)), 2);
        assert_eq!(whole_seconds_at_least_one(Duration::seconds(-5)), 1);
    }
}
