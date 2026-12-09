// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/ArrayMap.java
//   Copyright (C) 2013 The Android Open Source Project

//! Borrowed Native value facade for android.util.ArrayMap consumers. Its Rust
//! K/V borrowing contract remains distinct from the retained Native API path
//! in native_array_map_sdk_owner; it makes no erased-object/identity claim.
use std::borrow::Borrow;
mod immutable_empty;
#[cfg(native_framework_libcore)]
pub(crate) use immutable_empty::{immutable_empty, ImmutableEmptyMap, ImmutableGrowth};
#[cfg(not(native_framework_libcore))]
pub use immutable_empty::{immutable_empty, ImmutableEmptyMap, ImmutableGrowth};

/// Key hash supplied by its original class. String/Integer key paths are reached;
/// arbitrary Java Object/identity hashes are not invented here.
pub trait KeyHash {
    /// Original signed 32-bit class hash.
    fn original_hash(&self) -> i32;
}
impl KeyHash for str {
    fn original_hash(&self) -> i32 {
        self.encode_utf16().fold(0i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(unit)))
    }
}
impl KeyHash for String { fn original_hash(&self) -> i32 { self.as_str().original_hash() } }
impl KeyHash for [u16] {
    fn original_hash(&self) -> i32 {
        self.iter().fold(0i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(*unit)))
    }
}
impl KeyHash for Vec<u16> { fn original_hash(&self) -> i32 { self.as_slice().original_hash() } }
impl KeyHash for i32 { fn original_hash(&self) -> i32 { *self } }

/// Caller-owned ArrayMap fields, in the shared Framework class. A clone copies
/// keys and V references according to V's original semantics; it does not clone
/// a referenced class's mutable fields. The original default capacity is zero.
#[derive(Clone, Debug)]
pub struct ArrayMap<K, V> { entries: Vec<(i32, K, V)> }
impl<K, V> Default for ArrayMap<K, V> {
    fn default() -> Self { Self { entries: Vec::new() } }
}
impl<K, V> ArrayMap<K, V> {
    /// Original empty constructor, with no allocation until the first put.
    pub fn new() -> Self { Self::default() }
    /// Original allocArrays(capacity) before the first put. Native allocation
    /// failure returns before changing this fresh map's membership.
    pub fn try_with_capacity(capacity:usize)->Result<Self,std::collections::TryReserveError>{
        let mut entries=Vec::new();entries.try_reserve_exact(capacity)?;Ok(Self{entries})
    }
    /// Original ensureCapacity used by ArraySet.addAll(Collection) BEFORE its
    /// iteration. A failed allocation preserves this same old backing/state.
    pub fn try_ensure_capacity(&mut self,minimum:usize)->Result<(),std::collections::TryReserveError>{
        if self.entries.capacity()<minimum{self.entries.try_reserve_exact(minimum-self.entries.len())?;}Ok(())
    }
    /// Original current mSize.
    pub fn len(&self) -> usize { self.entries.len() }
    /// Original size==0 check.
    pub fn is_empty(&self) -> bool { self.entries.is_empty() }
    /// Original clear releases the occupied entries, retaining no class roots.
    pub fn clear(&mut self) { self.entries = Vec::new(); }
    /// Original keyAt order, not lexical or Rust randomized-hash order.
    pub fn keys(&self) -> impl DoubleEndedIterator<Item = &K> { self.entries.iter().map(|(_, key, _)| key) }
    /// Same occupied key slot, for original package-owner consumers whose live
    /// index is already valid. No new compatibility-policy guard is inserted.
    /// # Safety
    /// `index < len()` on this same serialized collection. This internal loan
    /// is not the public ArrayMap.keyAt invalid-index/target-SDK surface.
    pub unsafe fn key_at_unchecked(&self, index: usize) -> &K {
        &self.entries.get_unchecked(index).1
    }
    /// Original valueAt/values order, including equal-hash insertion order.
    pub fn values(&self) -> impl DoubleEndedIterator<Item = &V> { self.entries.iter().map(|(_, _, value)| value) }
    /// A native borrow of those same values; no copied class fields.
    pub fn values_mut(&mut self) -> impl DoubleEndedIterator<Item = &mut V> {
        self.entries.iter_mut().map(|(_, _, value)| value)
    }
    /// Original entry iteration over the same hash-sorted array.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (&K, &V)> {
        self.entries.iter().map(|(_, key, value)| (key, value))
    }
    /// Selected original removals; native mutable borrows preclude unsafe
    /// concurrent structural mutations, not concurrent class field updates.
    pub fn retain(&mut self, mut predicate: impl FnMut(&K, &mut V) -> bool) {
        let mut index = 0;
        while index < self.entries.len() {
            let (_, key, value) = &mut self.entries[index];
            if predicate(key, value) { index += 1; }
            else { drop(self.remove_at(index)); }
        }
    }
    fn remove_at(&mut self, index: usize) -> V {
        let old_size = self.entries.len();
        if old_size <= 1 {
            let (_, _, value) = self.entries.pop().expect("present original map entry");
            self.entries = Vec::new();
            return value;
        }
        let old_capacity = self.entries.capacity();
        if old_capacity > 8 && old_size < old_capacity / 3 {
            let capacity = if old_size > 8 { old_size + (old_size >> 1) } else { 8 };
            // Allocate before changing the original membership, then move the
            // same references. No class clone or additional business state.
            let replacement = Vec::with_capacity(capacity);
            let old_entries = std::mem::replace(&mut self.entries, replacement);
            let mut removed = None;
            for (old_index, entry) in old_entries.into_iter().enumerate() {
                if old_index == index { removed = Some(entry.2); }
                else { self.entries.push(entry); }
            }
            removed.expect("present original map entry")
        } else {
            self.entries.remove(index).2
        }
    }
}
impl<K: KeyHash + Eq, V> ArrayMap<K, V> {
    /// Same original add/put, with the original allocation failure returned to
    /// its Throwable boundary rather than aborting the Native process.
    pub fn try_insert(&mut self,key:K,value:V)->Result<Option<V>,std::collections::TryReserveError>{
        let index=match self.find(&key){Ok(index)=>return Ok(Some(std::mem::replace(&mut self.entries[index].2,value))),Err(index)=>index};
        if self.entries.len()==self.entries.capacity(){let size=self.entries.len();
            let capacity=if size>=8{size+(size>>1)}else if size>=4{8}else{4};
            self.entries.try_reserve_exact(capacity-size)?;}
        let code=key.original_hash();self.entries.insert(index,(code,key,value));Ok(None)
    }
    /// Rust's short exclusive entry loan on this SAME original array. The
    /// caller must finish this borrow before foreign/reentrant operations.
    pub fn entry(&mut self, key: K) -> Entry<'_, K, V> {
        Entry { map: self, key }
    }
    fn find<Q: ?Sized + KeyHash + Eq>(&self, key: &Q) -> Result<usize, usize> where K: Borrow<Q> {
        let code = key.original_hash();
        let index = match self.entries.binary_search_by_key(&code, |entry| entry.0) {
            Ok(index) => index, Err(index) => return Err(index),
        };
        if self.entries[index].1.borrow() == key { return Ok(index); }
        let mut end = index + 1;
        while end < self.entries.len() && self.entries[end].0 == code {
            if self.entries[end].1.borrow() == key { return Ok(end); }
            end += 1;
        }
        let mut start = index;
        while start != 0 && self.entries[start - 1].0 == code {
            start -= 1;
            if self.entries[start].1.borrow() == key { return Ok(start); }
        }
        // Original indexOf returns ~end after both collision scans miss.
        Err(end)
    }
    /// Original containsKey, testing the actual key class equality.
    pub fn contains_key<Q: ?Sized + KeyHash + Eq>(&self, key: &Q) -> bool where K: Borrow<Q> {
        self.find(key).is_ok()
    }
    /// Original get: same resident class value/reference, never a snapshot.
    pub fn get<Q: ?Sized + KeyHash + Eq>(&self, key: &Q) -> Option<&V> where K: Borrow<Q> {
        self.find(key).ok().map(|index| &self.entries[index].2)
    }
    /// A short native mutable field borrow at the original found index; the
    /// resident key and any mutable class allocation retain their identity.
    pub fn get_mut<Q: ?Sized + KeyHash + Eq>(&mut self, key: &Q) -> Option<&mut V> where K: Borrow<Q> {
        self.find(key).ok().map(|index| &mut self.entries[index].2)
    }
    /// Original replace leaves the key's original index; a new key enters at
    /// signed hash order, after its equal-hash run. Native allocation is the
    /// same ArrayMap's contiguous array, not a copied business map.
    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        let index = match self.find(&key) {
            Ok(index) => return Some(std::mem::replace(&mut self.entries[index].2, value)),
            Err(index) => index,
        };
        if self.entries.len() == self.entries.capacity() {
            let size = self.entries.len();
            let capacity = if size >= 8 { size + (size >> 1) } else if size >= 4 { 8 } else { 4 };
            self.entries.reserve_exact(capacity - size);
        }
        let code = key.original_hash();
        self.entries.insert(index, (code, key, value));
        None
    }
    /// Original remove discards this membership only. Independent delayed
    /// references to the same removed value continue to own that object.
    pub fn remove<Q: ?Sized + KeyHash + Eq>(&mut self, key: &Q) -> Option<V> where K: Borrow<Q> {
        let index = self.find(key).ok()?;
        Some(self.remove_at(index))
    }
}
impl<K, V> IntoIterator for ArrayMap<K, V> {
    type Item = (K, V);
    type IntoIter = IntoIter<K, V>;
    fn into_iter(self) -> Self::IntoIter {
        IntoIter(self.entries.into_iter())
    }
}
/// Consuming traversal of the original occupied array, without a second array
/// allocation or any copied mutable class fields.
pub struct IntoIter<K, V>(std::vec::IntoIter<(i32, K, V)>);
impl<K, V> Iterator for IntoIter<K, V> {
    type Item = (K, V);
    fn next(&mut self) -> Option<Self::Item> { self.0.next().map(|(_, key, value)| (key, value)) }
    fn size_hint(&self) -> (usize, Option<usize>) { self.0.size_hint() }
}
impl<K, V> DoubleEndedIterator for IntoIter<K, V> {
    fn next_back(&mut self) -> Option<Self::Item> { self.0.next_back().map(|(_, key, value)| (key, value)) }
}
impl<K, V> ExactSizeIterator for IntoIter<K, V> {}

/// A native convenience loan, with no independent map or retained class state.
pub struct Entry<'a, K, V> { map: &'a mut ArrayMap<K, V>, key: K }
impl<'a, K: KeyHash + Eq, V> Entry<'a, K, V> {
    /// Original get/put-if-absent; existing keys retain their collision slot.
    pub fn or_insert_with(self, value: impl FnOnce() -> V) -> &'a mut V {
        let index = match self.map.find(&self.key) {
            Ok(index) => index,
            Err(index) => { self.map.insert(self.key, value()); index },
        };
        &mut self.map.entries[index].2
    }
    /// Same operation with an already computed value.
    pub fn or_insert(self, value: V) -> &'a mut V { self.or_insert_with(|| value) }
    /// Same operation using the actual value type's empty constructor.
    pub fn or_default(self) -> &'a mut V where V: Default { self.or_insert_with(V::default) }
}
impl<K: KeyHash + Eq, V: PartialEq> PartialEq for ArrayMap<K, V> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().all(|(key, value)| other.get(key) == Some(value))
    }
}
impl<K: KeyHash + Eq, V: Eq> Eq for ArrayMap<K, V> {}
impl<K: KeyHash + Eq, V> FromIterator<(K, V)> for ArrayMap<K, V> {
    fn from_iter<T: IntoIterator<Item = (K, V)>>(values: T) -> Self {
        let mut map = Self::new(); for (key, value) in values { map.insert(key, value); } map
    }
}
impl<K: KeyHash + Eq, V, Q: ?Sized + KeyHash + Eq> std::ops::Index<&Q> for ArrayMap<K, V>
where K: Borrow<Q> {
    type Output = V;
    fn index(&self, key: &Q) -> &V { self.get(key).expect("occupied original ArrayMap key") }
}
/// Borrowed original valueAt-order traversal, without copying keys or class fields.
pub struct Iter<'a, K, V>(std::slice::Iter<'a, (i32, K, V)>);
impl<'a, K, V> Iterator for Iter<'a, K, V> {
    type Item = (&'a K, &'a V);
    fn next(&mut self) -> Option<Self::Item> { self.0.next().map(|(_, key, value)| (key, value)) }
}
impl<'a, K, V> DoubleEndedIterator for Iter<'a, K, V> {
    fn next_back(&mut self) -> Option<Self::Item> { self.0.next_back().map(|(_, key, value)| (key, value)) }
}
impl<'a, K, V> IntoIterator for &'a ArrayMap<K, V> {
    type Item = (&'a K, &'a V); type IntoIter = Iter<'a, K, V>;
    fn into_iter(self) -> Self::IntoIter { Iter(self.entries.iter()) }
}
