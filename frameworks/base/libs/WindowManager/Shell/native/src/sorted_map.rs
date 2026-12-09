// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0

/// A compact ordered map for Shell collections that normally hold a few entries.
pub(crate) struct SortedMap<K, V> {
    entries: Vec<(K, V)>,
}

impl<K, V> Default for SortedMap<K, V> {
    fn default() -> Self {
        Self { entries: Vec::new() }
    }
}

impl<K: Ord, V> SortedMap<K, V> {
    fn index(&self, key: &K) -> Result<usize, usize> {
        self.entries.binary_search_by(|(entry, _)| entry.cmp(key))
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn get_or_insert_with(&mut self, key: K, create: impl FnOnce() -> V) -> &mut V {
        let index = match self.index(&key) {
            Ok(index) => index,
            Err(index) => {
                self.entries.insert(index, (key, create()));
                index
            }
        };
        &mut self.entries[index].1
    }

    pub(crate) fn contains_key(&self, key: &K) -> bool {
        self.index(key).is_ok()
    }

    pub(crate) fn get(&self, key: &K) -> Option<&V> {
        self.index(key).ok().map(|index| &self.entries[index].1)
    }

    pub(crate) fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        self.index(key).ok().map(|index| &mut self.entries[index].1)
    }

    pub(crate) fn insert(&mut self, key: K, value: V) -> Option<V> {
        match self.index(&key) {
            Ok(index) => Some(std::mem::replace(&mut self.entries[index].1, value)),
            Err(index) => {
                self.entries.insert(index, (key, value));
                None
            }
        }
    }

    pub(crate) fn remove(&mut self, key: &K) -> Option<V> {
        self.index(key).ok().map(|index| self.entries.remove(index).1)
    }

    pub(crate) fn iter(&self) -> impl DoubleEndedIterator<Item = (&K, &V)> {
        self.entries.iter().map(|(key, value)| (key, value))
    }

    pub(crate) fn keys(&self) -> impl DoubleEndedIterator<Item = &K> {
        self.iter().map(|(key, _)| key)
    }

    pub(crate) fn values(&self) -> impl Iterator<Item = &V> {
        self.iter().map(|(_, value)| value)
    }
}

/// Pending and playing transitions use the native Binder key order.
pub(crate) type TransitionMap<V> = SortedMap<binder::SpIBinder, V>;
