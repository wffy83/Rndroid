// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Owned loans from the original per-instance HashMap. A clone retains the SAME
//! map; copying a Java map is an explicit iteration/put operation instead.
use super::{
    inherited::{Owner, Query, Scope, StoredKey, TreeFailure},
    Key, TableMap,
};
use native_handler_runtime::CallbackFailure;
use std::{
    borrow::Borrow,
    cmp::Ordering,
    sync::{Arc, Mutex, MutexGuard},
};

/// fields / member / same original table and Nodes / final map or iterator loan.
/// Returned K/V clones retain an original object, or copy a declared Native value;
/// callers with mutable object fields store their actual Arc, never a deep copy.
/// Construction binds a Native value type whose Clone performs only immutable
/// data copying or resident reference-count increments, for the entire map life.
pub struct HashMap<K, V> {
    pub(in crate::native_integer_hash_map) fields: Arc<Mutex<TableMap<K, V>>>,
}
impl<K, V> Clone for HashMap<K, V> {
    fn clone(&self) -> Self {
        Self {
            fields: self.fields.clone(),
        }
    }
}
impl<K, V> HashMap<K, V> {
    /// Creates one original map with a lazily allocated table.
    /// # Safety
    /// Every possible V::clone in this instance must be a nonvirtual data copy
    /// or resident retain: no application/foreign callback, map reentry, final
    /// object release, or Throwable construction. Clone alone does not prove
    /// this invariant. Store the actual Arc when the value is a mutable object.
    pub unsafe fn new() -> Self {
        Self {
            fields: Arc::new(Mutex::new(TableMap::new())),
        }
    }
    /// Original capacity constructor, before first table allocation.
    /// # Safety
    /// The same whole-lifetime V::clone invariant as new applies.
    pub unsafe fn with_capacity(capacity: usize) -> Self {
        Self {
            fields: Arc::new(Mutex::new(TableMap::with_capacity(capacity))),
        }
    }
    pub(in crate::native_integer_hash_map) fn read<R>(&self, read: impl FnOnce(&TableMap<K, V>) -> R) -> R {
        read(&lock(&self.fields))
    }
    pub(in crate::native_integer_hash_map) fn write<R>(&self, write: impl FnOnce(&mut TableMap<K, V>) -> R) -> R {
        write(&mut lock(&self.fields))
    }
    /// Number of the actual currently published mappings.
    pub fn len(&self) -> usize {
        self.read(TableMap::len)
    }
    /// Original size == 0 test.
    pub fn is_empty(&self) -> bool {
        self.read(TableMap::is_empty)
    }
    /// Original clear: modCount, size and current buckets commit before retirement.
    /// Neither retirement nor final user-object destruction holds a data guard.
    pub fn clear(&self) {
        self.write(|map| {
            map.mod_count = map.mod_count.wrapping_add(1);
            map.clear_membership();
        });
        self.drain();
    }
    pub(in crate::native_integer_hash_map) fn drain(&self) {
        loop {
            let retired = self.write(|map| {
                map.refresh_tree_ownership();
                map.pop_retired()
            });
            match retired {
                Some(node) => drop(node),
                None => break,
            }
        }
    }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn order(value: Ordering) -> i32 {
    match value {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    }
}
impl<K: Key + Clone> StoredKey for K {
    fn comparable(&self, other: &Self) -> Result<Option<i32>, CallbackFailure> {
        Ok(self.comparable_order(other).map(order))
    }
    fn tie_break(&self, other: &Self) -> Result<Ordering, CallbackFailure> {
        Ok(self.compare(other))
    }
}
pub(in crate::native_integer_hash_map) struct Borrowed<'a, K, Q: ?Sized> {
    pub(in crate::native_integer_hash_map) key: &'a Q,
    pub(in crate::native_integer_hash_map) stored: Option<&'a K>,
    pub(in crate::native_integer_hash_map) hash: i32,
}
impl<K: Key + Clone + Borrow<Q>, Q: ?Sized + Key> Query<K> for Borrowed<'_, K, Q> {
    fn spread_hash(&self) -> i32 {
        self.hash
    }
    fn matches(&self, stored: &K) -> Result<bool, CallbackFailure> {
        Ok(self.key == stored.borrow())
    }
    fn comparable(&self, stored: &K) -> Result<Option<i32>, CallbackFailure> {
        Ok(self.key.comparable_order(stored.borrow()).map(order))
    }
    fn tie_break(&self, stored: &K) -> Result<Ordering, CallbackFailure> {
        Ok(self.key.compare(stored.borrow()))
    }
    fn stored(&self) -> K {
        self.stored
            .expect("only an original put constructs a node")
            .clone()
    }
}
// The plain selected Native value profile has no virtual subclass hooks. These
// are precisely HashMap's original empty hook implementations, not fallbacks.
// All instances can only originate from the unsafe constructors above; their
// whole-lifetime value-type invariant justifies these storage-loan clones.
unsafe impl<K: Key + Clone, V: Clone> Owner for HashMap<K, V> {
    type Key = K;
    type Value = V;
    type Input = V;
    type Output = V;
    fn read<R>(&self, f: impl FnOnce(Option<&TableMap<K, V>>) -> R) -> R {
        self.read(|map| f(Some(map)))
    }
    fn write<R>(&self, f: impl FnOnce(Option<&mut TableMap<K, V>>) -> R) -> R {
        self.write(|map| f(Some(map)))
    }
    fn changed(&self) {}
    fn new_value(&self, _: &K, value: &V, _: bool) -> Result<V, CallbackFailure> {
        Ok(value.clone())
    }
    fn replacement_value(&self, _: &K, value: &V, _: bool) -> Result<V, CallbackFailure> {
        Ok(value.clone())
    }
    fn replace(&self, index: usize, value: &V) -> V {
        self.write(|map| std::mem::replace(&mut map.entries[index].value, value.clone()))
    }
    fn value(&self, value: &V) -> V {
        value.clone()
    }
    fn accessed(&self, _: &V) {}
    fn removed(&self, _: &V) {}
    fn inserted(&self, _: bool) -> Result<(), CallbackFailure> {
        Ok(())
    }
    fn tree_failure(&self, error: TreeFailure) -> CallbackFailure {
        tree_failure(error)
    }
}
pub(in crate::native_integer_hash_map) fn tree_failure(error: TreeFailure) -> CallbackFailure {
    match error {
        TreeFailure::NullRoot => native_throwable_sdk::null_pointer_message(Some(&"Attempt to read from field 'java.util.HashMap$TreeNode java.util.HashMap$TreeNode.parent' on a null object reference in method 'void java.util.HashMap$TreeNode.removeTreeNode(java.util.HashMap, java.util.HashMap$Node[], boolean)'".encode_utf16().collect::<Vec<_>>())),
        TreeFailure::ClassCast => native_throwable_sdk::class_cast_message(Some(&"java.util.HashMap$Node cannot be cast to java.util.HashMap$TreeNode".encode_utf16().collect::<Vec<_>>())),
    }
}
impl<K: Key + Clone, V: Clone> HashMap<K, V> {
    /// Reads the same current value. Its owned loan outlives every storage guard.
    pub fn get_key<Q: ?Sized + Key>(&self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
    {
        let query = Borrowed::<K, Q> {
            key,
            stored: None,
            hash: super::spread_hash(key.class_hash()),
        };
        // This facade's Key operations are statically infallible; the same
        // shared engine's declared/Linked key paths propagate their real CF.
        let scope = Scope::new(self);
        scope
            .get(&query, |value| value)
            .expect("plain Key has no throwable operation")
    }
    /// Original putVal, sharing lookup, tree mutation and growth with object maps.
    pub fn put(&self, key: K, value: V) -> Result<Option<V>, CallbackFailure> {
        let query = Borrowed {
            key: &key,
            stored: Some(&key),
            hash: super::spread_hash(key.class_hash()),
        };
        Scope::new(self).put(&query, &value, true)
    }
    /// Original removeNode; a captured node/value survives unlink and all guards.
    pub fn remove_key<Q: ?Sized + Key>(&self, key: &Q) -> Result<Option<V>, CallbackFailure>
    where
        K: Borrow<Q>,
    {
        let query = Borrowed::<K, Q> {
            key,
            stored: None,
            hash: super::spread_hash(key.class_hash()),
        };
        Scope::new(self).remove(&query)
    }
    /// Explicit native toArray field projection, with one destination array.
    /// Captures the original source table. Each immutable original key is
    /// pinned before the guard ends; projection and foreign retains run unlocked.
    /// This explicit toArray has one destination, without a temporary key array.
    pub fn keys_to_array<R>(
        &self,
        copy: fn(&K) -> R,
    ) -> Result<Vec<R>, std::collections::TryReserveError> {
        let scope = Scope::new(self);
        let mut output = Vec::new();
        output.try_reserve_exact(self.len())?;
        for bin in 0..scope.table.len() {
            let mut next = scope.with_read(|_| scope.table[bin].first);
            while let Some(at) = next {
                let (key, following) = scope.with_read(|map| {
                    let node = &map.entries[at];
                    (node.key.clone(), node.next)
                });
                next = following;
                output.push(copy(&key));
            }
        }
        Ok(output)
    }
    /// Existing infallible Native value-array projection, with its original
    /// allocation policy. Android fallible callers use keys_to_array directly.
    pub fn copied_keys(&self) -> Vec<K> {
        self.keys_to_array(Clone::clone)
            .unwrap_or_else(|_| std::alloc::handle_alloc_error(std::alloc::Layout::new::<K>()))
    }
    /// Original live HashIterator, not a snapshot of the map or its members.
    pub fn iter_entries(&self) -> Entries<K, V> {
        Entries {
            cursor: super::cursor::KeyCursor::new(self.clone()),
            failed: false,
        }
    }
}
/// cursor / member / same original map plus next/current Node roots / iterator DROP.
/// Iteration preserves original modCount failure and never holds a field guard
/// while the caller consumes the retained key/value or its final release.
pub struct Entries<K, V> {
    cursor: super::cursor::KeyCursor<K, V>,
    failed: bool,
}
impl<K: Clone, V: Clone> Iterator for Entries<K, V> {
    type Item = Result<(K, V), CallbackFailure>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.failed || !self.cursor.has_next() {
            return None;
        }
        match self.cursor.next_entry() {
            Ok(value) => Some(Ok(value)),
            Err(error) => {
                self.failed = true;
                Some(Err(error))
            }
        }
    }
}
impl<V: Clone> HashMap<i32, V> {
    /// Integer-key value read, with no new box.
    pub fn get(&self, key: i32) -> Option<V> {
        self.get_key(&key)
    }
    /// Actual bucket/bin iteration with independently retained values.
    pub fn iter(&self) -> Entries<i32, V> {
        self.iter_entries()
    }
}
impl<V: Clone> HashMap<String, V> {
    /// String value lookup over the same actual map.
    pub fn get(&self, key: &str) -> Option<V> {
        self.get_key(key)
    }
    /// Original String-key removeNode.
    pub fn remove(&self, key: &str) -> Result<Option<V>, CallbackFailure> {
        self.remove_key(key)
    }
    /// Original live iterator; each String is the declared Native value channel.
    pub fn iter(&self) -> Entries<String, V> {
        self.iter_entries()
    }
}

impl HashMap<i32, i32> {
    /// Original merge(pixel,1,Integer::sum), including pre-growth/head insertion.
    pub fn increment(&self, key: i32) -> Result<(), CallbackFailure> {
        let query = Borrowed {
            key: &key,
            stored: Some(&key),
            hash: super::spread_hash(key),
        };
        let mut scope = Scope::new(self);
        scope.prepare(true)?;
        let (first, tree, old, count) = scope.computed_lookup(&query)?;
        if let Some(index) = old {
            self.write(|map| map.entries[index].value = map.entries[index].value.wrapping_add(1));
        } else {
            scope.computed_insert(&query, &1, first, tree, count)?;
            self.write(|map| {
                map.mod_count = map.mod_count.wrapping_add(1);
                map.size = map.size.wrapping_add(1);
            });
        }
        Ok(())
    }
}
