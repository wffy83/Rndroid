// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native process-local owner of Android 14's `android.content.pm.UserPackage` interner.
//!
//! The cache is shared by every Framework client in one process, starts disabled until User
//! publishes the valid user IDs, and retains at most 1,000 interned values per valid user. Package
//! removal deletes exactly one `(user, package)` entry after PackageList observers have run.

#[cfg(not(native_framework_libcore))]
extern crate self as native_user_package;

use once_cell::sync::OnceCell;
use rand::{rngs::OsRng, Rng};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, MutexGuard};

/// API-34 `UserPackage.MAX_NUM_CACHED_ENTRIES_PER_USER`.
const MAX_NUM_CACHED_ENTRIES_PER_USER: usize = 1_000;
const PURGE_DIVISOR: usize = 100;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Interned identity of one Android package in one user.
///
/// Equality and hashing deliberately ignore object identity, matching API 34. Callers which need
/// to observe interning can use [`Arc::ptr_eq`].
#[derive(Eq)]
pub struct UserPackage {
    user_id: i32,
    package_name: Arc<str>,
}

impl UserPackage {
    /// Android user ID carried by this value.
    pub fn user_id(&self) -> i32 {
        self.user_id
    }

    /// Package name carried by this value.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }
}

impl PartialEq for UserPackage {
    fn eq(&self, other: &Self) -> bool {
        self.user_id == other.user_id && self.package_name == other.package_name
    }
}

impl Hash for UserPackage {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.user_id.hash(state);
        self.package_name.hash(state);
    }
}

impl fmt::Display for UserPackage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "<{}>{}", self.user_id, self.package_name)
    }
}

impl fmt::Debug for UserPackage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}

struct CacheState {
    valid_user_ids: BTreeSet<i32>,
    entries: BTreeMap<i32, BTreeMap<Arc<str>, Arc<UserPackage>>>,
}

impl CacheState {
    fn new() -> Self {
        Self {
            valid_user_ids: BTreeSet::new(),
            entries: BTreeMap::new(),
        }
    }
}

/// One process' shared `UserPackage` cache.
///
/// The public process singleton below is the production instance. Keeping the state in a concrete
/// owner also lets conformance tests exercise lock and lifetime behavior without resetting a
/// global shared by concurrently running tests.
struct UserPackageCache {
    state: Mutex<CacheState>,
}

impl UserPackageCache {
    fn new() -> Self {
        Self {
            state: Mutex::new(CacheState::new()),
        }
    }

    /// Returns the shared object for a valid user, or an uncached value for an invalid user.
    fn intern(&self, user_id: i32, package_name: &str) -> Arc<UserPackage> {
        let mut state = lock_unpoisoned(&self.state);
        if !state.valid_user_ids.contains(&user_id) {
            return Arc::new(UserPackage {
                user_id,
                package_name: Arc::from(package_name),
            });
        }

        if let Some(cached) = state
            .entries
            .get(&user_id)
            .and_then(|packages| packages.get(package_name))
        {
            return Arc::clone(cached);
        }

        Self::purge_if_full(&mut state, user_id);
        let package_name: Arc<str> = Arc::from(package_name);
        let value = Arc::new(UserPackage {
            user_id,
            package_name: Arc::clone(&package_name),
        });
        state
            .entries
            .entry(user_id)
            .or_default()
            .insert(package_name, Arc::clone(&value));
        value
    }

    /// Replaces the valid-user projection and releases every cached value for removed users.
    fn set_valid_user_ids(&self, user_ids: &[i32]) {
        let valid_user_ids = user_ids.iter().copied().collect::<BTreeSet<_>>();
        let mut state = lock_unpoisoned(&self.state);
        state
            .entries
            .retain(|user_id, _| valid_user_ids.contains(user_id));
        state.valid_user_ids = valid_user_ids;
    }

    /// Removes exactly one cached `(user, package)` value.
    ///
    /// Existing client `Arc`s remain valid, as Java references do. A later lookup creates a new
    /// identity, and the removed value and its interned name are released when the last client
    /// dies.
    fn remove(&self, user_id: i32, package_name: &str) {
        let mut state = lock_unpoisoned(&self.state);
        let remove_user_map = state
            .entries
            .get_mut(&user_id)
            .map(|packages| {
                packages.remove(package_name);
                packages.is_empty()
            })
            .unwrap_or(false);
        if remove_user_map {
            state.entries.remove(&user_id);
        }
    }

    fn purge_if_full(state: &mut CacheState, user_id: i32) {
        let Some(packages) = state.entries.get_mut(&user_id) else {
            return;
        };
        if packages.len() < MAX_NUM_CACHED_ENTRIES_PER_USER {
            return;
        }

        let purge_count = (MAX_NUM_CACHED_ENTRIES_PER_USER / PURGE_DIVISOR).max(1);
        // API 34 deliberately chooses random positions rather than an LRU or deterministic
        // eviction order, so frequently re-interned packages are not systematically selected.
        let mut random = OsRng;
        for _ in 0..purge_count {
            if packages.is_empty() {
                break;
            }
            let index = random.gen_range(0..packages.len());
            let key = packages
                .keys()
                .nth(index)
                .cloned()
                .expect("purge index is bounded by the cache length");
            packages.remove(&key);
        }
    }

    #[cfg(test)]
    fn len_for_user(&self, user_id: i32) -> usize {
        lock_unpoisoned(&self.state)
            .entries
            .get(&user_id)
            .map(BTreeMap::len)
            .unwrap_or(0)
    }
}

static PROCESS_CACHE: OnceCell<Arc<UserPackageCache>> = OnceCell::new();

fn process_cache() -> Arc<UserPackageCache> {
    Arc::clone(PROCESS_CACHE.get_or_init(|| Arc::new(UserPackageCache::new())))
}

/// API-34 `UserPackage.of(userId, packageName)` on the process-shared cache.
pub fn of(user_id: i32, package_name: &str) -> Arc<UserPackage> {
    process_cache().intern(user_id, package_name)
}

/// API-34 `UserPackage.setValidUserIds`, called with User owner's complete current projection.
pub fn set_valid_user_ids(user_ids: &[i32]) {
    process_cache().set_valid_user_ids(user_ids);
}

/// API-34 `UserPackage.removeFromCache(userId, packageName)`.
pub fn remove_from_cache(user_id: i32, package_name: &str) {
    process_cache().remove(user_id, package_name);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Barrier, Weak};
    use std::thread;

    #[test]
    fn valid_user_lookup_interns_and_invalid_user_lookup_does_not() {
        let cache = UserPackageCache::new();
        cache.set_valid_user_ids(&[0]);

        let first = cache.intern(0, "com.android.example");
        let second = cache.intern(0, "com.android.example");
        assert!(Arc::ptr_eq(&first, &second));

        let invalid_first = cache.intern(10, "com.android.example");
        let invalid_second = cache.intern(10, "com.android.example");
        assert!(!Arc::ptr_eq(&invalid_first, &invalid_second));
        assert_eq!(invalid_first, invalid_second);
    }

    #[test]
    fn removal_releases_cache_ownership_and_changes_identity() {
        let cache = UserPackageCache::new();
        cache.set_valid_user_ids(&[0, 10]);
        let old = cache.intern(0, "com.android.removed");
        let old_weak = Arc::downgrade(&old);
        let other_package = cache.intern(0, "com.android.kept");
        let other_user = cache.intern(10, "com.android.removed");

        cache.remove(0, "com.android.removed");
        let replacement = cache.intern(0, "com.android.removed");
        assert!(!Arc::ptr_eq(&old, &replacement));
        assert_eq!(old, replacement);
        assert!(Arc::ptr_eq(
            &other_package,
            &cache.intern(0, "com.android.kept")
        ));
        assert!(Arc::ptr_eq(
            &other_user,
            &cache.intern(10, "com.android.removed")
        ));

        drop(old);
        assert!(old_weak.upgrade().is_none());
    }

    #[test]
    fn valid_user_replacement_purges_removed_user_resources() {
        let cache = UserPackageCache::new();
        cache.set_valid_user_ids(&[0, 10]);
        let removed = cache.intern(10, "com.android.profile");
        let removed_weak: Weak<UserPackage> = Arc::downgrade(&removed);

        cache.set_valid_user_ids(&[0]);
        assert_eq!(cache.len_for_user(10), 0);
        drop(removed);
        assert!(removed_weak.upgrade().is_none());
        let uncached_a = cache.intern(10, "com.android.profile");
        let uncached_b = cache.intern(10, "com.android.profile");
        assert!(!Arc::ptr_eq(&uncached_a, &uncached_b));
    }

    #[test]
    fn cache_never_exceeds_api_34_per_user_limit() {
        let cache = UserPackageCache::new();
        cache.set_valid_user_ids(&[0]);
        for index in 0..(MAX_NUM_CACHED_ENTRIES_PER_USER * 2) {
            cache.intern(0, &format!("com.android.app{index}"));
            assert!(cache.len_for_user(0) <= MAX_NUM_CACHED_ENTRIES_PER_USER);
        }
    }

    #[test]
    fn concurrent_lookup_and_removal_preserve_a_single_current_generation() {
        let cache = Arc::new(UserPackageCache::new());
        cache.set_valid_user_ids(&[0]);
        let original = cache.intern(0, "com.android.concurrent");
        let barrier = Arc::new(Barrier::new(3));

        let lookup_cache = Arc::clone(&cache);
        let lookup_barrier = Arc::clone(&barrier);
        let lookup = thread::spawn(move || {
            lookup_barrier.wait();
            let observed = lookup_cache.intern(0, "com.android.concurrent");
            lookup_barrier.wait();
            observed
        });

        let removal_cache = Arc::clone(&cache);
        let removal_barrier = Arc::clone(&barrier);
        let removal = thread::spawn(move || {
            removal_barrier.wait();
            removal_cache.remove(0, "com.android.concurrent");
            removal_barrier.wait();
        });

        barrier.wait();
        barrier.wait();
        removal.join().unwrap();
        let raced = lookup.join().unwrap();
        let current = cache.intern(0, "com.android.concurrent");

        // The lookup linearizes either before removal (old identity) or after it (current one).
        assert!(Arc::ptr_eq(&raced, &original) || Arc::ptr_eq(&raced, &current));
        assert!(!Arc::ptr_eq(&original, &current));
    }
}
