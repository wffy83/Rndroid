// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Selected LinkedHashMap<String,V> insertion-order operations (accessOrder=false).
//! State remains one original per-instance map. hashlink provides mature node
//! storage, but its move-to-back convenience methods are intentionally not used.
use hashlink::linked_hash_map::{Entry, Iter};

/// Original insertion-order map used by AccountManagerService's accountCache.
pub struct LinkedStringMap<V>(hashlink::LinkedHashMap<String, V>);
impl<V> LinkedStringMap<V> {
    /// Creates the original empty insertion-order map.
    pub fn new() -> Self {
        Self(hashlink::LinkedHashMap::new())
    }
    /// Clears entries without replacing this map allocation or retaining old values.
    pub fn clear(&mut self) {
        self.0.clear();
    }
    /// Reads an entry without changing its original linked position.
    pub fn get(&self, key: &str) -> Option<&V> {
        self.0.get(key)
    }
    /// Borrows the same value without changing insertion order.
    pub fn get_mut(&mut self, key: &str) -> Option<&mut V> {
        self.0.get_mut(key)
    }
    /// Original put: replacing a value preserves key position and returns the
    /// previous value. A new key is appended, including after remove/reinsert.
    pub fn insert(&mut self, key: String, value: V) -> Option<V> {
        match self.0.entry(key) {
            Entry::Occupied(entry) => Some(std::mem::replace(entry.into_mut(), value)),
            Entry::Vacant(entry) => {
                entry.insert(value);
                None
            }
        }
    }
    /// Original lookup/create for a retained same ArrayList value.
    pub fn get_or_insert_default(&mut self, key: String) -> &mut V
    where
        V: Default,
    {
        match self.0.entry(key) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(V::default()),
        }
    }
    /// Unlinks only this key; a later insertion is a new tail entry.
    pub fn remove(&mut self, key: &str) -> Option<V> {
        self.0.remove(key)
    }
    /// Values in original insertion order, borrowing the same objects.
    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.0.values()
    }
    /// Entries in original insertion order.
    pub fn iter(&self) -> Iter<'_, String, V> {
        self.0.iter()
    }
}
impl<V> Default for LinkedStringMap<V> {
    fn default() -> Self {
        Self::new()
    }
}
impl<'a, V> IntoIterator for &'a LinkedStringMap<V> {
    type Item = (&'a String, &'a V);
    type IntoIter = Iter<'a, String, V>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}
