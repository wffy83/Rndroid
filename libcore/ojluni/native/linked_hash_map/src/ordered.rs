// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LinkedHashMap node hooks and live ordered iterator. All hashing,
//! lookup, bucket/tree mutation and resize execute the inherited Core HashMap.
use native_handler_runtime::CallbackFailure;
use crate::native_integer_hash_map::{
    inherited::{Owner, Query, Scope, StoredKey, TreeFailure},
    TableMap,
};
use std::{
    cmp::Ordering,
    sync::{Arc, Mutex, MutexGuard, Weak},
};

/// Original selected key's actual virtual operations, evaluated without loans.
/// Clone is only a same-object retain or a declared Native immutable value copy.
pub trait Key: Clone {
    /// Original hashCode before HashMap.hash.
    fn hash_code(&self) -> Result<i32, CallbackFailure>;
    /// Original identity-or-equals, with this query as receiver.
    fn equals(&self, other: &Self) -> Result<bool, CallbackFailure>;
    /// Positive Comparable operation, or known non-Comparable.
    fn compare_to(&self, other: &Self) -> Result<Option<i32>, CallbackFailure>;
    /// Original tieBreakOrder when comparison cannot choose a direction.
    fn tie_break(&self, other: &Self) -> Result<Ordering, CallbackFailure>;
}
#[derive(Clone)]
#[doc(hidden)]
pub struct Stored<K>(K);
impl<K: Key> StoredKey for Stored<K> {
    fn comparable(&self, other: &Self) -> Result<Option<i32>, CallbackFailure> {
        self.0.compare_to(&other.0)
    }
    fn tie_break(&self, other: &Self) -> Result<Ordering, CallbackFailure> {
        self.0.tie_break(&other.0)
    }
}
struct Lookup<'a, K> {
    key: &'a K,
    hash: i32,
}
impl<K: Key> Query<Stored<K>> for Lookup<'_, K> {
    fn spread_hash(&self) -> i32 {
        self.hash
    }
    fn matches(&self, key: &Stored<K>) -> Result<bool, CallbackFailure> {
        self.key.equals(&key.0)
    }
    fn comparable(&self, key: &Stored<K>) -> Result<Option<i32>, CallbackFailure> {
        self.key.compare_to(&key.0)
    }
    fn tie_break(&self, key: &Stored<K>) -> Result<Ordering, CallbackFailure> {
        self.key.tie_break(&key.0)
    }
    fn stored(&self) -> Stored<K> {
        Stored(self.key.clone())
    }
}
fn lookup<K: Key>(key: &K) -> Result<Lookup<'_, K>, CallbackFailure> {
    let hash = key.hash_code()? as u32;
    Ok(Lookup {
        key,
        hash: (hash ^ (hash >> 16)) as i32,
    })
}
#[doc(hidden)]
pub struct Node<K, V> {
    key: K,
    value: Mutex<V>,
    before: Mutex<Weak<Node<K, V>>>,
    after: Mutex<Option<Arc<Node<K, V>>>>,
}
impl<K, V> Drop for Node<K, V> {
    fn drop(&mut self) {
        let mut next = self
            .after
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        while let Some(node) = next {
            match Arc::try_unwrap(node) {
                Ok(mut node) => {
                    next = node
                        .after
                        .get_mut()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .take();
                    drop(node);
                }
                Err(node) => {
                    drop(node);
                    break;
                }
            }
        }
    }
}
struct Links<K, V> {
    head: Option<Arc<Node<K, V>>>,
    tail: Option<Arc<Node<K, V>>>,
}
struct Fields<K, V> {
    inherited: Mutex<TableMap<Stored<K>, Arc<Node<K, V>>>>,
    links: Mutex<Links<K, V>>,
    access_order: bool,
}
/// fields / member / same original inherited table and linked node order / final map or cursor.
/// Fields.inherited / member / original HashMap table and Nodes / clear or final fields.
/// Fields.links.head,tail / member / original first/last Nodes / transfer, unlink, clear or fields DROP.
/// Node.key,value / member / original objects / replacement or node retirement after all loans.
/// Node.before / weak / original predecessor / unlink, transfer or final node.
/// Node.after / member / original successor / unlink, transfer or final node.
/// No cache lookup table, second key index or class authority is introduced.
pub struct LinkedMap<K, V> {
    fields: Arc<Fields<K, V>>,
}
impl<K, V> Clone for LinkedMap<K, V> {
    fn clone(&self) -> Self {
        Self {
            fields: self.fields.clone(),
        }
    }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
impl<K, V> LinkedMap<K, V> {
    /// Original initialCapacity/loadFactor=.75/accessOrder constructor.
    /// # Safety
    /// For this instance's whole lifetime V::clone must only copy immutable
    /// Native data or increment resident counters. It must not invoke foreign
    /// callbacks, reenter this map, release an object or construct a Throwable:
    /// current node values are retained under their original short field loan.
    pub unsafe fn new(capacity: usize, access_order: bool) -> Self {
        Self {
            fields: Arc::new(Fields {
                inherited: Mutex::new(TableMap::with_capacity(capacity)),
                links: Mutex::new(Links {
                    head: None,
                    tail: None,
                }),
                access_order,
            }),
        }
    }
    /// Original no-argument constructor, with HashMap's default lazy threshold.
    /// # Safety
    /// The same whole-lifetime V::clone invariant as new applies.
    pub unsafe fn new_default() -> Self {
        Self {
            fields: Arc::new(Fields {
                inherited: Mutex::new(TableMap::new()),
                links: Mutex::new(Links {
                    head: None,
                    tail: None,
                }),
                access_order: false,
            }),
        }
    }
    /// Original current size, without changing access order.
    pub fn size(&self) -> i32 {
        lock(&self.fields.inherited).len() as i32
    }
    /// Original size == 0.
    pub fn is_empty(&self) -> bool {
        self.size() == 0
    }
    fn mod_count(&self) -> u32 {
        lock(&self.fields.inherited).modification_count()
    }
    fn head(&self) -> Option<Arc<Node<K, V>>> {
        lock(&self.fields.links).head.clone()
    }
}
impl<K: Key, V: Clone> LinkedMap<K, V> {
    /// Original getNode, then afterNodeAccess, then the same node's CURRENT value.
    pub fn get(&self, key: &K) -> Result<Option<V>, CallbackFailure> {
        let query = lookup(key)?;
        Scope::new(self).get(&query, |node| {
            node.map(|node| {
                self.accessed(&node);
                let value = lock(&node.value).clone();
                value
            })
        })
    }
    /// Original containsKey has no afterNodeAccess hook.
    pub fn contains_key(&self, key: &K) -> Result<bool, CallbackFailure> {
        let query = lookup(key)?;
        Scope::new(self).get(&query, |node| node.is_some())
    }
    /// Original putVal with replacement/access and new/insertion hooks.
    pub fn put(&self, key: K, value: V) -> Result<Option<V>, CallbackFailure> {
        let query = lookup(&key)?;
        Scope::new(self).put(&query, &value, true)
    }
    /// Original removeNode unlinks the original ordered node before returning V.
    pub fn remove(&self, key: &K) -> Result<Option<V>, CallbackFailure> {
        let query = lookup(key)?;
        Scope::new(self).remove(&query)
    }
    /// Original super.clear(), then head=tail=null, with final retirement unlocked.
    pub fn clear(&self) -> Result<(), CallbackFailure> {
        let scope = Scope::new(self);
        scope.clear();
        let (head, tail) = {
            let mut links = lock(&self.fields.links);
            (links.head.take(), links.tail.take())
        };
        drop(head);
        drop(tail);
        drop(scope);
        Ok(())
    }
    /// Original eldest Entry key/value loan, independent of following mutation.
    pub fn eldest(&self) -> Option<(K, V)> {
        self.head().map(|node| {
            let value = lock(&node.value).clone();
            (node.key.clone(), value)
        })
    }
    /// Original live entry iterator, sharing this map's modCount and actual links.
    pub fn iterator(&self) -> EntryIterator<K, V> {
        EntryIterator {
            map: self.clone(),
            expected: self.mod_count(),
            next: self.head(),
            current: None,
        }
    }
    /// Original LinkedHashMap(Map): fresh insertion-order table, live source iterator.
    pub fn copy(&self) -> Result<Self, CallbackFailure> {
        // This instance already binds the same V invariant; copying it does not
        // admit a different value type or a foreign Clone implementation.
        let result = unsafe { Self::new_default() };
        let size = self.size();
        if size > 0 {
            let threshold = ((size as f32 / 0.75) + 1.0) as usize;
            *lock(&result.fields.inherited) = TableMap::with_capacity(threshold.min(1 << 30));
            let mut iterator = self.iterator();
            while iterator.has_next() {
                let (key, value) = iterator.next_entry()?;
                let query = lookup(&key)?;
                Scope::new(&result).put(&query, &value, false)?;
            }
        }
        Ok(result)
    }
    fn link_last(&self, node: &Arc<Node<K, V>>) {
        let (old_head, old_tail, old_after, previous) = {
            let mut links = lock(&self.fields.links);
            let previous = links.tail.clone();
            *lock(&node.before) = previous.as_ref().map_or_else(Weak::new, Arc::downgrade);
            let old_after = previous
                .as_ref()
                .and_then(|previous| lock(&previous.after).replace(node.clone()));
            let old_head = if previous.is_none() {
                links.head.replace(node.clone())
            } else {
                None
            };
            let old_tail = links.tail.replace(node.clone());
            (old_head, old_tail, old_after, previous)
        };
        drop(old_head);
        drop(old_tail);
        drop(old_after);
        drop(previous);
    }
    fn transfer(&self, old: &Arc<Node<K, V>>, new: &Arc<Node<K, V>>) {
        let previous = lock(&old.before).upgrade();
        let next = lock(&old.after).clone();
        *lock(&new.before) = previous.as_ref().map_or_else(Weak::new, Arc::downgrade);
        *lock(&new.after) = next.clone();
        let (retired_head, retired_tail, retired_after) = {
            let mut links = lock(&self.fields.links);
            let retired_head = if previous.is_none() {
                links.head.replace(new.clone())
            } else {
                None
            };
            let retired_after = previous
                .as_ref()
                .and_then(|previous| lock(&previous.after).replace(new.clone()));
            let retired_tail = if let Some(next) = &next {
                *lock(&next.before) = Arc::downgrade(new);
                None
            } else {
                links.tail.replace(new.clone())
            };
            (retired_head, retired_tail, retired_after)
        };
        drop(retired_head);
        drop(retired_tail);
        drop(retired_after);
        drop(previous);
        drop(next);
    }
}
unsafe impl<K: Key, V: Clone> Owner for LinkedMap<K, V> {
    type Key = Stored<K>;
    type Value = Arc<Node<K, V>>;
    type Input = V;
    type Output = V;
    fn read<R>(&self, f: impl FnOnce(Option<&TableMap<Self::Key, Self::Value>>) -> R) -> R {
        f(Some(&lock(&self.fields.inherited)))
    }
    fn write<R>(&self, f: impl FnOnce(Option<&mut TableMap<Self::Key, Self::Value>>) -> R) -> R {
        f(Some(&mut lock(&self.fields.inherited)))
    }
    fn changed(&self) {}
    fn new_value(
        &self,
        key: &Stored<K>,
        value: &V,
        _: bool,
    ) -> Result<Self::Value, CallbackFailure> {
        let node = Arc::new(Node {
            key: key.0.clone(),
            value: Mutex::new(value.clone()),
            before: Mutex::new(Weak::new()),
            after: Mutex::new(None),
        });
        self.link_last(&node);
        Ok(node)
    }
    fn replacement_value(
        &self,
        key: &Stored<K>,
        old: &Self::Value,
        _: bool,
    ) -> Result<Self::Value, CallbackFailure> {
        let value = lock(&old.value).clone();
        let node = Arc::new(Node {
            key: key.0.clone(),
            value: Mutex::new(value),
            before: Mutex::new(Weak::new()),
            after: Mutex::new(None),
        });
        self.transfer(old, &node);
        Ok(node)
    }
    fn replace(&self, index: usize, value: &V) -> V {
        let node = lock(&self.fields.inherited).entry_value(index).clone();
        let previous = std::mem::replace(&mut *lock(&node.value), value.clone());
        previous
    }
    fn value(&self, node: &Self::Value) -> V {
        lock(&node.value).clone()
    }
    fn accessed(&self, node: &Self::Value) {
        if !self.fields.access_order {
            return;
        }
        let last = lock(&self.fields.links).tail.clone();
        if last.as_ref().is_some_and(|last| Arc::ptr_eq(last, node)) {
            return;
        }
        let previous = lock(&node.before).upgrade();
        let next = lock(&node.after).take();
        let (mut old_head, mut old_before, mut old_last) = (None, None, None);
        let old_after = previous
            .as_ref()
            .map(|previous| std::mem::replace(&mut *lock(&previous.after), next.clone()))
            .flatten();
        {
            let mut links = lock(&self.fields.links);
            if previous.is_none() {
                old_head = std::mem::replace(&mut links.head, next.clone());
            }
            if let Some(next) = &next {
                *lock(&next.before) = previous.as_ref().map_or_else(Weak::new, Arc::downgrade);
            }
            let last = if next.is_none() {
                previous.as_ref()
            } else {
                last.as_ref()
            };
            if let Some(last) = last {
                *lock(&node.before) = Arc::downgrade(last);
                old_before = lock(&last.after).replace(node.clone());
            } else {
                old_last = links.head.replace(node.clone());
            }
            let old_tail = links.tail.replace(node.clone());
            drop(links);
            drop(old_tail);
        }
        lock(&self.fields.inherited).modified();
        drop(old_head);
        drop(old_after);
        drop(old_before);
        drop(old_last);
        drop(previous);
        drop(next);
        drop(last);
    }
    fn removed(&self, node: &Self::Value) {
        let previous = lock(&node.before).upgrade();
        let next = lock(&node.after).take();
        *lock(&node.before) = Weak::new();
        let (old_head, old_tail, old_after) = {
            let mut links = lock(&self.fields.links);
            let old_head = if previous.is_none() {
                std::mem::replace(&mut links.head, next.clone())
            } else {
                None
            };
            let old_after = previous
                .as_ref()
                .and_then(|previous| std::mem::replace(&mut *lock(&previous.after), next.clone()));
            let old_tail = if let Some(next) = &next {
                *lock(&next.before) = previous.as_ref().map_or_else(Weak::new, Arc::downgrade);
                None
            } else {
                std::mem::replace(&mut links.tail, previous.clone())
            };
            (old_head, old_tail, old_after)
        };
        drop(old_head);
        drop(old_tail);
        drop(old_after);
        drop(previous);
        drop(next);
    }
    fn inserted(&self, _: bool) -> Result<(), CallbackFailure> {
        Ok(())
    } // original removeEldestEntry returns false
    fn tree_failure(&self, error: TreeFailure) -> CallbackFailure {
        match error {
            TreeFailure::NullRoot => native_throwable_sdk::null_pointer_message(Some(&"Attempt to read from field 'java.util.HashMap$TreeNode java.util.HashMap$TreeNode.parent' on a null object reference in method 'void java.util.HashMap$TreeNode.removeTreeNode(java.util.HashMap, java.util.HashMap$Node[], boolean)'".encode_utf16().collect::<Vec<_>>())),
            TreeFailure::ClassCast => native_throwable_sdk::class_cast_message(Some(&"java.util.LinkedHashMap$LinkedHashMapEntry cannot be cast to java.util.HashMap$TreeNode".encode_utf16().collect::<Vec<_>>())),
        }
    }
}
/// map / member / same original map / iterator release.
/// next,current / member / actual ordered nodes, not a snapshot / advancement or release.
pub struct EntryIterator<K, V> {
    map: LinkedMap<K, V>,
    expected: u32,
    next: Option<Arc<Node<K, V>>>,
    current: Option<Arc<Node<K, V>>>,
}
impl<K: Clone, V: Clone> EntryIterator<K, V> {
    /// Original hasNext observes next only.
    pub fn has_next(&self) -> bool {
        self.next.is_some()
    }
    /// Original modCount gate precedes exhaustion; advance precedes result reads.
    pub fn next_entry(&mut self) -> Result<(K, V), CallbackFailure> {
        if self.expected != self.map.mod_count() {
            return Err(native_throwable_sdk::concurrent_modification_failure());
        }
        let node = self.next.clone().ok_or_else(|| {
            native_throwable_sdk::runtime_exception_declared_message(
                "java.util.NoSuchElementException",
                None,
            )
        })?;
        let next = lock(&node.after).clone();
        self.next = next;
        self.current = Some(node.clone());
        let value = lock(&node.value).clone();
        Ok((node.key.clone(), value))
    }
}
