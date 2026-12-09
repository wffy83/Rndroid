// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ThemedResourceCache's weak groups and generation checks; each ResourcesImpl owns its cache.
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Mutex;

type Entries<W> = BTreeMap<i64, W>;
struct State<K, W> {
    themed: Option<BTreeMap<K, Entries<W>>>,
    null_themed: Option<Entries<W>>,
    unthemed: Option<Entries<W>>,
}

/// Weak-entry cache. K is the original consumer's immutable ThemeKey, not a synthetic identity.
pub struct ThemedResourceCache<K, W> {
    state: Mutex<State<K, W>>,
    generation: AtomicI32,
}

impl<K, W> Default for ThemedResourceCache<K, W> {
    fn default() -> Self {
        Self {
            state: Mutex::new(State {
                themed: None,
                null_themed: None,
                unthemed: None,
            }),
            generation: AtomicI32::new(0),
        }
    }
}

impl<K: Ord + Clone, W> ThemedResourceCache<K, W> {
    /// A separate read, not a transaction combined with lookup.
    pub fn generation(&self) -> i32 {
        self.generation.load(Ordering::Relaxed)
    }

    /// Themed/null-themed first. A present expired weak entry does not fall back to unthemed.
    pub fn get<T>(
        &self,
        key: i64,
        theme: Option<&K>,
        upgrade: impl Fn(&W) -> Option<T>,
    ) -> Option<T> {
        let state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        let themed = match theme {
            Some(theme) => state.themed.as_ref().and_then(|themes| themes.get(theme)),
            None => state.null_themed.as_ref(),
        };
        if let Some(entry) = themed.and_then(|entries| entries.get(&key)) {
            return upgrade(entry);
        }
        state
            .unthemed
            .as_ref()
            .and_then(|entries| entries.get(&key))
            .and_then(upgrade)
    }

    /// Creates the group before checking generation. -1 allows insertion regardless of generation.
    pub fn put(
        &self,
        key: i64,
        theme: Option<&K>,
        generation: i32,
        uses_theme: bool,
        downgrade: impl FnOnce() -> W,
    ) {
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        let entries = if !uses_theme {
            state.unthemed.get_or_insert_with(BTreeMap::new)
        } else if let Some(theme) = theme {
            state
                .themed
                .get_or_insert_with(BTreeMap::new)
                .entry(theme.clone())
                .or_default()
        } else {
            state.null_themed.get_or_insert_with(BTreeMap::new)
        };
        if generation == -1 || generation == self.generation() {
            entries.insert(key, downgrade());
        }
    }

    /// Prunes expired/invalid entries and advances generation, including changes=0.
    /// The callback performs the original concrete cache's weak upgrade and invalidation rule.
    pub fn on_configuration_change(&self, changes: u32, mut invalid: impl FnMut(&W, u32) -> bool) {
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(themes) = state.themed.as_mut() {
            themes.retain(|_, entries| {
                entries.retain(|_, entry| !invalid(entry, changes));
                !entries.is_empty()
            });
        }
        if let Some(entries) = state.null_themed.as_mut() {
            entries.retain(|_, e| !invalid(e, changes));
        }
        if let Some(entries) = state.unthemed.as_mut() {
            entries.retain(|_, e| !invalid(e, changes));
        }
        self.generation.fetch_add(1, Ordering::Relaxed);
    }

    /// Clears entries without discarding allocated groups or changing the generation.
    pub fn clear(&self) {
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(themes) = state.themed.as_mut() {
            themes.clear();
        }
        if let Some(entries) = state.unthemed.as_mut() {
            entries.clear();
        }
        if let Some(entries) = state.null_themed.as_mut() {
            entries.clear();
        }
    }
}

/// Configuration.needNewResources always includes assets-path and font-scale change bits.
pub fn need_new_resources(changes: u32, interesting: u32) -> bool {
    changes & (interesting | 0x8000_0000 | 0x4000_0000) != 0
}
