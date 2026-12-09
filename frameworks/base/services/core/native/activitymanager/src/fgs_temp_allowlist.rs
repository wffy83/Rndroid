// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ActivityManager's elapsed-realtime foreground-service temporary allowlist.

use native_framework::native_handler_runtime::elapsed_realtime_millis;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

const DEFAULT_MAX_SIZE: usize = 100;
const PER_USER_RANGE: i32 = 100_000;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

trait ElapsedRealtimeClock: Send + Sync {
    fn now_millis(&self) -> u64;
}

struct SystemElapsedRealtimeClock;

impl ElapsedRealtimeClock for SystemElapsedRealtimeClock {
    fn now_millis(&self) -> u64 {
        elapsed_realtime_millis()
    }
}

/// Mechanical Native form of API-34 `FgsTempAllowList<E>`.
pub struct FgsTempAllowList<E> {
    entries: Mutex<BTreeMap<i32, (i64, E)>>,
    max_size: usize,
    clock: Arc<dyn ElapsedRealtimeClock>,
}

impl<E: Clone> Default for FgsTempAllowList<E> {
    fn default() -> Self {
        Self::new()
    }
}

impl<E: Clone> FgsTempAllowList<E> {
    /// Creates the API-34 default list, whose advisory maximum is 100 entries.
    pub fn new() -> Self {
        Self::with_clock(DEFAULT_MAX_SIZE, Arc::new(SystemElapsedRealtimeClock))
    }

    /// Creates a list with AOSP's invalid-size fallback to the default maximum.
    pub fn with_max_size(max_size: i32) -> Self {
        let max_size = if max_size <= 0 {
            log::error!(
                "Invalid FgsTempAllowList maxSize:{max_size}, force default maxSize:{DEFAULT_MAX_SIZE}"
            );
            DEFAULT_MAX_SIZE
        } else {
            max_size as usize
        };
        Self::with_clock(max_size, Arc::new(SystemElapsedRealtimeClock))
    }

    fn with_clock(max_size: usize, clock: Arc<dyn ElapsedRealtimeClock>) -> Self {
        Self {
            entries: Mutex::new(BTreeMap::new()),
            max_size,
            clock,
        }
    }

    /// Adds or extends one UID entry. Non-positive durations are logged and ignored.
    pub fn add(&self, uid: i32, duration_millis: i64, entry: E) {
        let mut entries = lock_unpoisoned(&self.entries);
        if duration_millis <= 0 {
            log::error!("FgsTempAllowList bad duration:{duration_millis} key: {uid}");
            return;
        }
        // Sample under mLock: contention must not consume the newly granted duration.
        let now = self.clock.now_millis() as i64;
        if entries.len() > self.max_size {
            log::warn!(
                "FgsTempAllowList length:{} exceeds maxSize{}",
                entries.len(),
                self.max_size
            );
            entries.retain(|_, (expiration, _)| *expiration >= now);
        }
        let expiration = now.wrapping_add(duration_millis);
        let replace = entries
            .get(&uid)
            .map(|(existing, _)| *existing < expiration)
            .unwrap_or(true);
        if replace {
            entries.insert(uid, (expiration, entry));
        }
    }

    /// Returns an unexpired entry and lazily removes an expired one.
    pub fn get(&self, uid: i32) -> Option<(i64, E)> {
        let mut entries = lock_unpoisoned(&self.entries);
        let (expiration, _) = entries.get(&uid)?;
        // Original get does not read the clock for an absent key. A waiting lookup must
        // check expiry after acquiring the same lock as add/remove, not against stale time.
        if *expiration < self.clock.now_millis() as i64 {
            entries.remove(&uid);
            return None;
        }
        entries
            .get(&uid)
            .map(|(expiration, entry)| (*expiration, entry.clone()))
    }

    /// Returns whether a UID has an unexpired entry.
    pub fn is_allowed(&self, uid: i32) -> bool {
        self.get(uid).is_some()
    }

    /// Removes one exact UID.
    pub fn remove_uid(&self, uid: i32) {
        lock_unpoisoned(&self.entries).remove(&uid);
    }

    /// Removes entries for one appId across every Android user.
    pub fn remove_app_id(&self, app_id: i32) {
        lock_unpoisoned(&self.entries).retain(|uid, _| *uid % PER_USER_RANGE != app_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TestClock(AtomicU64);

    impl TestClock {
        fn new(now: u64) -> Self {
            Self(AtomicU64::new(now))
        }

        fn set(&self, now: u64) {
            self.0.store(now, Ordering::SeqCst);
        }
    }

    impl ElapsedRealtimeClock for TestClock {
        fn now_millis(&self) -> u64 {
            self.0.load(Ordering::SeqCst)
        }
    }

    #[test]
    fn expiration_extension_and_strict_deadline_match_api34() {
        let clock = Arc::new(TestClock::new(100));
        let list = FgsTempAllowList::with_clock(100, clock.clone());
        list.add(10_001, 50, "first");
        list.add(10_001, 20, "shorter");
        list.add(10_001, 50, "equal deadline must preserve original reason");
        assert_eq!(list.get(10_001), Some((150, "first")));
        clock.set(150);
        assert!(list.is_allowed(10_001));
        clock.set(151);
        assert!(!list.is_allowed(10_001));
        assert_eq!(list.get(10_001), None);
    }

    #[test]
    fn advisory_limit_cleans_only_expired_entries_before_a_later_add() {
        let clock = Arc::new(TestClock::new(10));
        let list = FgsTempAllowList::with_clock(1, clock.clone());
        list.add(10_001, 1, "expired");
        list.add(10_002, 100, "live");
        // AOSP checks `size > maxSize` before adding, so the second add may exceed the limit.
        assert_eq!(lock_unpoisoned(&list.entries).len(), 2);
        clock.set(12);
        list.add(10_003, 100, "new");
        assert_eq!(lock_unpoisoned(&list.entries).len(), 2);
        assert!(!list.is_allowed(10_001));
        assert!(list.is_allowed(10_002));
        assert!(list.is_allowed(10_003));
    }

    #[test]
    fn non_positive_duration_and_cross_user_app_id_removal_match_aosp() {
        let clock = Arc::new(TestClock::new(10));
        let list = FgsTempAllowList::with_clock(100, clock);
        list.add(10_001, 0, "ignored");
        assert!(!list.is_allowed(10_001));
        list.add(10_001, 10, "user0");
        list.add(1_010_001, 10, "user10");
        list.add(10_002, 10, "other");
        list.remove_app_id(10_001);
        assert!(!list.is_allowed(10_001));
        assert!(!list.is_allowed(1_010_001));
        assert!(list.is_allowed(10_002));
    }
}
