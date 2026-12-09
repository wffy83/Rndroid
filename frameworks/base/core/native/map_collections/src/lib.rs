// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! android.util.MapCollections.java: live collection views and their iterators.
//! The concrete ArrayMap/ArraySet retains its own fields and col* operations.
//! T is an original object handle: cloning T must retain the same object, not
//! copy that object's fields. Retains must not invoke class callbacks (Arc handles
//! satisfy this); virtual calls are explicit Owner operations outside data loans.
//! No VM types, backing map/set storage or class cache lives here.

#[cfg(not(native_framework_libcore))]
extern crate self as native_map_collections;

use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, Weak};

/// Original Throwable failures, propagated without replacement or string parsing.
pub type Result<T> = std::result::Result<T, CallbackFailure>;
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn unsupported() -> CallbackFailure {
    native_throwable_sdk::unsupported_operation_message(None)
}
fn null_pointer() -> CallbackFailure {
    native_throwable_sdk::null_pointer_failure()
}
fn illegal_state() -> CallbackFailure {
    native_throwable_sdk::illegal_state_message(None)
}
fn exhausted() -> CallbackFailure {
    native_throwable_sdk::runtime_exception_declared_message(
        "java.util.NoSuchElementException",
        None,
    )
}
fn invalid_entry() -> CallbackFailure {
    native_throwable_sdk::illegal_state_message(Some(
        &"This container does not support retaining Map.Entry objects"
            .encode_utf16()
            .collect::<Vec<_>>(),
    ))
}

/// Actual Iterator virtuals. Implementations retain their original collection.
pub trait Cursor<T> {
    /// Original hasNext, including an external iterator's actual failure.
    fn has_next(&self) -> Result<bool>;
    /// Original next; None is a null element, not iterator exhaustion.
    fn next(&self) -> Result<Option<T>>;
    /// Original remove on this same iterator.
    fn remove(&self) -> Result<()>;
}
/// Actual Collection operations used by MapCollections; no collection is copied.
pub trait Collection<T> {
    /// Original size.
    fn size(&self) -> Result<i32>;
    /// Original contains, with a nullable argument.
    fn contains(&self, value: Option<&T>) -> Result<bool>;
    /// Original iterator construction, before the first hasNext call.
    fn iterator(&self) -> Result<Box<dyn Cursor<T>>>;
    /// Original containsAll. KeySet overrides this with its colGetMap path.
    fn contains_all(&self, collection: Option<&dyn Collection<T>>) -> Result<bool> {
        let iterator = collection.ok_or_else(null_pointer)?.iterator()?;
        while iterator.has_next()? {
            let value = iterator.next()?;
            if !self.contains(value.as_ref())? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
/// Actual Set capability. None at an equals boundary means a non-Set or null.
pub trait Set<T>: Collection<T> {
    /// Token of the same LIVE Set allocation, shared by all its native facades.
    /// It is only compared while both sets are retained, never used as a hash.
    fn set_identity(&self) -> usize;
}
/// Actual Map.Entry virtual getters, including their original failures.
pub trait Entry<T> {
    /// Original getKey.
    fn key(&self) -> Result<Option<T>>;
    /// Original getValue.
    fn value(&self) -> Result<Option<T>>;
}
/// A real entry iterator loan. The next Entry is kept alive through receive;
/// no erased per-entry box or entry snapshot is required by Native adapters.
pub trait BorrowedEntryCursor<T> {
    /// Original hasNext.
    fn has_next(&self) -> Result<bool>;
    /// Original next followed by a synchronous nullable actual Entry loan.
    fn with_next(
        &self,
        receive: &mut dyn FnMut(Option<&dyn Entry<T>>) -> Result<bool>,
    ) -> Result<bool>;
}
/// Original Collection.iterator with the complete iterator/source loan held.
pub trait BorrowedEntries<T> {
    /// Constructs the actual iterator once, before any iteration callback.
    fn with_iterator(
        &self,
        receive: &mut dyn FnMut(&dyn BorrowedEntryCursor<T>) -> Result<bool>,
    ) -> Result<bool>;
}
struct EntriesLoan<'a, T> {
    source: &'a dyn Collection<Arc<dyn Entry<T>>>,
}
impl<T: 'static> BorrowedEntries<T> for EntriesLoan<'_, T> {
    fn with_iterator(
        &self,
        receive: &mut dyn FnMut(&dyn BorrowedEntryCursor<T>) -> Result<bool>,
    ) -> Result<bool> {
        struct IteratorLoan<'a, T> {
            source: &'a dyn Cursor<Arc<dyn Entry<T>>>,
        }
        impl<T: 'static> BorrowedEntryCursor<T> for IteratorLoan<'_, T> {
            fn has_next(&self) -> Result<bool> {
                self.source.has_next()
            }
            fn with_next(
                &self,
                receive: &mut dyn FnMut(Option<&dyn Entry<T>>) -> Result<bool>,
            ) -> Result<bool> {
                let entry = self.source.next()?;
                receive(entry.as_deref())
            }
        }
        let source = self.source.iterator()?;
        receive(&IteratorLoan { source: &*source })
    }
}
/// The four Map operations used by the original static helper methods.
pub trait MapAccess<T> {
    /// Original Map.size.
    fn map_size(&self) -> Result<i32>;
    /// Original Map.containsKey.
    fn contains_key(&self, key: Option<&T>) -> Result<bool>;
    /// Original Map.remove; returned objects retain their actual identity.
    fn remove_key(&self, key: Option<&T>) -> Result<Option<T>>;
    /// Original keySet().iterator(), without an element snapshot.
    fn keys_iterator(&self) -> Result<Box<dyn Cursor<T>>>;
}
/// The nine original col* methods plus the real element class virtuals.
/// Every implementation ends its field loans before a virtual call or return.
/// None represents null; T::clone retains the same original allocation.
pub trait Owner<T: Clone>: 'static {
    /// Original colGetSize.
    fn col_get_size(&self) -> i32;
    /// Original colGetEntry, including live index/offset failures.
    fn col_get_entry(&self, index: i32, offset: i32) -> Result<Option<T>>;
    /// Original colIndexOfKey.
    fn col_index_of_key(&self, key: Option<&T>) -> Result<i32>;
    /// Original colIndexOfValue.
    fn col_index_of_value(&self, value: Option<&T>) -> Result<i32>;
    /// Original colGetMap; ArraySet's implementation throws UnsupportedOperationException.
    fn col_get_map(&self) -> Result<&dyn MapAccess<T>>;
    /// Original colPut.
    fn col_put(&self, key: Option<T>, value: Option<T>) -> Result<()>;
    /// Original colSetValue.
    fn col_set_value(&self, index: i32, value: Option<T>) -> Result<Option<T>>;
    /// Original colRemoveAt.
    fn col_remove_at(&self, index: i32) -> Result<()>;
    /// Original colClear.
    fn col_clear(&self) -> Result<()>;
    /// Element equality, including the original same-instance shortcut where
    /// that Native type has actual instance identity. The declaring owner
    /// keeps this short-circuit before its receiver-directed equals callback;
    /// MapCollections itself does not demand a universal Object identity API.
    fn object_equals(&self, left: &T, right: Option<&T>) -> Result<bool>;
    /// Virtual hashCode of a nonnull original object.
    fn object_hash(&self, value: &T) -> Result<i32>;
    /// Virtual toString; a custom implementation may itself return null.
    fn object_text(&self, value: &T) -> Result<Option<Vec<u16>>>;
}
fn objects_equal<T: Clone, O: Owner<T>>(
    owner: &O,
    left: Option<&T>,
    right: Option<&T>,
) -> Result<bool> {
    match (left, right) {
        (None, None) => Ok(true),
        (None, Some(_)) => Ok(false),
        (Some(a), b) => owner.object_equals(a, b),
    }
}
fn object_hash<T: Clone, O: Owner<T>>(owner: &O, value: Option<&T>) -> Result<i32> {
    match value {
        None => Ok(0),
        Some(value) => owner.object_hash(value),
    }
}
fn object_text<T: Clone, O: Owner<T>>(owner: &O, value: Option<&T>) -> Result<Vec<u16>> {
    let text = value.map(|v| owner.object_text(v)).transpose()?.flatten();
    Ok(text.unwrap_or_else(|| "null".encode_utf16().collect()))
}

// A cached view's identity contains no strong inward owner edge. An escaping
// View independently retains the original owner, which owns these caches.
struct ViewIdentity;
/// owner / backedge / same original ArrayMap or ArraySet / owner destruction.
/// entry_set / member / original cached EntrySet identity / helper destruction.
/// key_set / member / original cached KeySet identity / helper destruction.
/// values / member / original cached ValuesCollection identity / helper destruction.
///
/// Construct once inside the concrete owner, using Arc::new_cyclic's Weak.
/// This breaks only the native cache->owner cycle; external views/iterators keep
/// the actual owner alive as the original inner objects do.
pub struct MapCollections<O> {
    owner: Weak<O>,
    entry_set: Mutex<Option<Arc<ViewIdentity>>>,
    key_set: Mutex<Option<Arc<ViewIdentity>>>,
    values: Mutex<Option<Arc<ViewIdentity>>>,
}
impl<O> MapCollections<O> {
    /// Original helper construction for this one concrete owner.
    pub fn new(owner: Weak<O>) -> Self {
        Self {
            owner,
            entry_set: Mutex::new(None),
            key_set: Mutex::new(None),
            values: Mutex::new(None),
        }
    }
    fn view(&self, slot: &Mutex<Option<Arc<ViewIdentity>>>) -> Result<View<O>> {
        let owner = self.owner.upgrade().ok_or_else(illegal_state)?;
        let identity = {
            lock(slot)
                .get_or_insert_with(|| Arc::new(ViewIdentity))
                .clone()
        };
        Ok(View { identity, owner })
    }
    /// Original getEntrySet; repeated calls return the same view identity.
    pub fn entry_set(&self) -> Result<EntrySet<O>> {
        Ok(EntrySet(self.view(&self.entry_set)?))
    }
    /// Original getKeySet.
    pub fn key_set(&self) -> Result<KeySet<O>> {
        Ok(KeySet(self.view(&self.key_set)?))
    }
    /// Original getValues.
    pub fn values(&self) -> Result<ValuesCollection<O>> {
        Ok(ValuesCollection(self.view(&self.values)?))
    }
}
/// identity / external hold / same cached view allocation / last view handle.
/// owner / external hold / original concrete owner / last escaping view or iterator.
struct View<O> {
    identity: Arc<ViewIdentity>,
    owner: Arc<O>,
}
impl<O> Clone for View<O> {
    fn clone(&self) -> Self {
        Self {
            identity: self.identity.clone(),
            owner: self.owner.clone(),
        }
    }
}
impl<O> View<O> {
    fn identity(&self) -> usize {
        Arc::as_ptr(&self.identity) as usize
    }
}
/// 0 / external hold / original EntrySet view and owner (View holder table) / last handle.
pub struct EntrySet<O>(View<O>);
/// 0 / external hold / original KeySet view and owner (View holder table) / last handle.
pub struct KeySet<O>(View<O>);
/// 0 / external hold / original ValuesCollection and owner (View holder table) / last handle.
pub struct ValuesCollection<O>(View<O>);
impl<O> Clone for EntrySet<O> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<O> Clone for KeySet<O> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<O> Clone for ValuesCollection<O> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

#[derive(Clone, Copy)]
struct ArrayState {
    size: i32,
    index: i32,
    can_remove: bool,
}
/// owner / external hold / original col* owner / iterator destruction.
/// read,remove / callback declarations / same owner's entry/removal operations / iterator destruction.
/// state contains only the original iterator's scalar fields; no loan crosses col*.
pub struct ArrayIterator<T, O> {
    owner: Arc<O>,
    offset: i32,
    state: Mutex<ArrayState>,
    read: fn(&O, i32, i32) -> Result<Option<T>>,
    remove: fn(&O, i32) -> Result<()>,
    _element: std::marker::PhantomData<fn() -> T>,
}
impl<T: Clone, O: Owner<T>> ArrayIterator<T, O> {
    /// Original ArrayIterator(offset), capturing colGetSize once.
    pub fn new(owner: Arc<O>, offset: i32) -> Self {
        Self::from_accessors(
            owner,
            offset,
            O::col_get_size,
            O::col_get_entry,
            O::col_remove_at,
        )
    }
}
impl<T, O> ArrayIterator<T, O> {
    /// Same ArrayIterator for an owner exposing only the three operations it
    /// actually uses. This avoids imposing unused Map.Entry virtuals on Set.
    /// Accessors belong to the retained owner and end field loans before return.
    pub fn from_accessors(
        owner: Arc<O>,
        offset: i32,
        size: fn(&O) -> i32,
        read: fn(&O, i32, i32) -> Result<Option<T>>,
        remove: fn(&O, i32) -> Result<()>,
    ) -> Self {
        let size = size(&owner);
        Self {
            owner,
            offset,
            read,
            remove,
            state: Mutex::new(ArrayState {
                size,
                index: 0,
                can_remove: false,
            }),
            _element: std::marker::PhantomData,
        }
    }
}
impl<T, O> Cursor<T> for ArrayIterator<T, O> {
    fn has_next(&self) -> Result<bool> {
        let s = lock(&self.state);
        Ok(s.index < s.size)
    }
    fn next(&self) -> Result<Option<T>> {
        if !self.has_next()? {
            return Err(exhausted());
        }
        let index = lock(&self.state).index;
        let result = (self.read)(&self.owner, index, self.offset)?;
        let mut state = lock(&self.state);
        state.index = state.index.wrapping_add(1);
        state.can_remove = true;
        Ok(result)
    }
    fn remove(&self) -> Result<()> {
        let index = {
            let mut state = lock(&self.state);
            if !state.can_remove {
                drop(state);
                return Err(illegal_state());
            }
            state.index = state.index.wrapping_sub(1);
            state.size = state.size.wrapping_sub(1);
            state.can_remove = false;
            state.index
        };
        (self.remove)(&self.owner, index)
    }
}
#[derive(Clone, Copy)]
struct MapState {
    end: i32,
    index: i32,
    valid: bool,
}
/// owner / external hold / same original map / last iterator or Entry handle.
/// The iterator IS its Map.Entry. next_entry clones that same Arc, never a tuple.
pub struct MapIterator<T, O> {
    owner: Arc<O>,
    state: Mutex<MapState>,
    _element: std::marker::PhantomData<fn() -> T>,
}
impl<T: Clone, O: Owner<T>> MapIterator<T, O> {
    /// Original MapIterator, capturing the original end index.
    pub fn new(owner: Arc<O>) -> Arc<Self> {
        Arc::new(Self::new_state(owner))
    }
    /// Same original state inline in a typed Native facade's one allocation.
    /// No second iterator/entry state or per-entry wrapper is allocated.
    pub fn new_state(owner: Arc<O>) -> Self {
        let end = owner.col_get_size().wrapping_sub(1);
        Self {
            owner,
            state: Mutex::new(MapState {
                end,
                index: -1,
                valid: false,
            }),
            _element: std::marker::PhantomData,
        }
    }
    /// Original hasNext, independent of later owner size changes.
    pub fn has_next(&self) -> bool {
        let s = lock(&self.state);
        s.index < s.end
    }
    /// Original next, returning this exact iterator allocation as its Entry.
    pub fn next_entry(self: &Arc<Self>) -> Result<Arc<Self>> {
        self.advance()?;
        Ok(self.clone())
    }
    /// Original next's scalar transition, used by the same inline state.
    pub fn advance(&self) -> Result<()> {
        if !self.has_next() {
            return Err(exhausted());
        }
        let mut state = lock(&self.state);
        state.index = state.index.wrapping_add(1);
        state.valid = true;
        Ok(())
    }
    /// Original remove: owner removal happens BEFORE iterator field updates.
    pub fn remove(&self) -> Result<()> {
        let state = *lock(&self.state);
        if !state.valid {
            return Err(illegal_state());
        }
        self.owner.col_remove_at(state.index)?;
        let mut state = lock(&self.state);
        state.index = state.index.wrapping_sub(1);
        state.end = state.end.wrapping_sub(1);
        state.valid = false;
        Ok(())
    }
    fn index(&self) -> Result<i32> {
        let state = *lock(&self.state);
        if state.valid {
            Ok(state.index)
        } else {
            Err(invalid_entry())
        }
    }
    /// Original Entry.setValue.
    pub fn set_value(&self, value: Option<T>) -> Result<Option<T>> {
        self.owner.col_set_value(self.index()?, value)
    }
    /// Original Entry.equals; validates this Entry even when comparing it to itself.
    pub fn equals(&self, other: Option<&dyn Entry<T>>) -> Result<bool> {
        self.index()?;
        let Some(other) = other else {
            return Ok(false);
        };
        let theirs = other.key()?;
        let index = lock(&self.state).index;
        let mine = self.owner.col_get_entry(index, 0)?;
        if !objects_equal(&*self.owner, theirs.as_ref(), mine.as_ref())? {
            return Ok(false);
        }
        let theirs = other.value()?;
        let index = lock(&self.state).index;
        let mine = self.owner.col_get_entry(index, 1)?;
        objects_equal(&*self.owner, theirs.as_ref(), mine.as_ref())
    }
    /// Original Entry.hashCode, reading both entries before invoking their hashes.
    pub fn hash_code(&self) -> Result<i32> {
        self.index()?;
        let index = lock(&self.state).index;
        let key = self.owner.col_get_entry(index, 0)?;
        let index = lock(&self.state).index;
        let value = self.owner.col_get_entry(index, 1)?;
        Ok(object_hash(&*self.owner, key.as_ref())? ^ object_hash(&*self.owner, value.as_ref())?)
    }
    /// Original getKey() + "=" + getValue(), including conversion callback order.
    pub fn to_string(&self) -> Result<Vec<u16>> {
        let key = self.key()?;
        let mut text = object_text(&*self.owner, key.as_ref())?;
        text.try_reserve(1)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        text.push(61);
        let value = self.value()?;
        let value = object_text(&*self.owner, value.as_ref())?;
        text.try_reserve(value.len())
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        text.extend(value);
        Ok(text)
    }
}
impl<T: Clone, O: Owner<T>> Entry<T> for MapIterator<T, O> {
    fn key(&self) -> Result<Option<T>> {
        self.owner.col_get_entry(self.index()?, 0)
    }
    fn value(&self) -> Result<Option<T>> {
        self.owner.col_get_entry(self.index()?, 1)
    }
}
/// iterator / external hold / same MapIterator/Entry / cursor destruction.
/// This synchronous trait facade has no Object identity of its own; its actual
/// iterator allocation is the contained MapIterator returned by next.
struct EntryCursor<T, O> {
    iterator: Arc<MapIterator<T, O>>,
}
impl<T: Clone + 'static, O: Owner<T>> Cursor<Arc<dyn Entry<T>>> for EntryCursor<T, O> {
    fn has_next(&self) -> Result<bool> {
        Ok(self.iterator.has_next())
    }
    fn next(&self) -> Result<Option<Arc<dyn Entry<T>>>> {
        Ok(Some(self.iterator.next_entry()?))
    }
    fn remove(&self) -> Result<()> {
        self.iterator.remove()
    }
}

impl<O> EntrySet<O> {
    /// Same original cached EntrySet allocation.
    pub fn same_view(&self, other: &Self) -> bool {
        self.0.identity() == other.0.identity()
    }
    /// Original unsupported add, including a null argument.
    pub fn add<T>(&self, _entry: Option<&dyn Entry<T>>) -> Result<bool> {
        Err(unsupported())
    }
    /// Original addAll, committing each successful put before the next entry.
    pub fn add_all<T: Clone + 'static>(
        &self,
        entries: Option<&dyn Collection<Arc<dyn Entry<T>>>>,
    ) -> Result<bool>
    where
        O: Owner<T>,
    {
        let source = entries.map(|source| EntriesLoan { source });
        self.add_all_borrowed(
            source
                .as_ref()
                .map(|source| source as &dyn BorrowedEntries<T>),
        )
    }
    /// Same addAll body, accepting a finite original Entry loan instead of
    /// requiring an additional heap wrapper for an erased Native key/value.
    pub fn add_all_borrowed<T: Clone>(
        &self,
        entries: Option<&dyn BorrowedEntries<T>>,
    ) -> Result<bool>
    where
        O: Owner<T>,
    {
        let before = self.0.owner.col_get_size();
        entries
            .ok_or_else(null_pointer)?
            .with_iterator(&mut |iterator| {
                while iterator.has_next()? {
                    iterator.with_next(&mut |entry| {
                        let entry = entry.ok_or_else(null_pointer)?;
                        let key = entry.key()?;
                        let value = entry.value()?;
                        self.0.owner.col_put(key, value)?;
                        Ok(true)
                    })?;
                }
                Ok(true)
            })?;
        Ok(before != self.0.owner.col_get_size())
    }
    /// Original clear.
    pub fn clear<T: Clone>(&self) -> Result<()>
    where
        O: Owner<T>,
    {
        self.0.owner.col_clear()
    }
    /// Original contains; None is an argument without Map.Entry capability.
    pub fn contains<T: Clone>(&self, entry: Option<&dyn Entry<T>>) -> Result<bool>
    where
        O: Owner<T>,
    {
        let Some(entry) = entry else {
            return Ok(false);
        };
        let key = entry.key()?;
        let index = self.0.owner.col_index_of_key(key.as_ref())?;
        if index < 0 {
            return Ok(false);
        }
        let mine = self.0.owner.col_get_entry(index, 1)?;
        let theirs = entry.value()?;
        objects_equal(&*self.0.owner, mine.as_ref(), theirs.as_ref())
    }
    /// Original containsAll, iterating the actual supplied collection.
    pub fn contains_all<T: Clone + 'static>(
        &self,
        entries: Option<&dyn Collection<Arc<dyn Entry<T>>>>,
    ) -> Result<bool>
    where
        O: Owner<T>,
    {
        let source = entries.map(|source| EntriesLoan { source });
        self.contains_all_borrowed(
            source
                .as_ref()
                .map(|source| source as &dyn BorrowedEntries<T>),
        )
    }
    /// Same containsAll loop over one original nullable Entry at a time.
    pub fn contains_all_borrowed<T: Clone>(
        &self,
        entries: Option<&dyn BorrowedEntries<T>>,
    ) -> Result<bool>
    where
        O: Owner<T>,
    {
        entries
            .ok_or_else(null_pointer)?
            .with_iterator(&mut |iterator| {
                while iterator.has_next()? {
                    if !iterator.with_next(&mut |entry| self.contains(entry))? {
                        return Ok(false);
                    }
                }
                Ok(true)
            })
    }
    /// Original size.
    pub fn size<T: Clone>(&self) -> i32
    where
        O: Owner<T>,
    {
        self.0.owner.col_get_size()
    }
    /// Original isEmpty.
    pub fn is_empty<T: Clone>(&self) -> bool
    where
        O: Owner<T>,
    {
        self.size() == 0
    }
    /// Original iterator; each new iterator has its own single Entry allocation.
    pub fn iterator<T: Clone>(&self) -> Arc<MapIterator<T, O>>
    where
        O: Owner<T>,
    {
        MapIterator::new(self.0.owner.clone())
    }
    /// Same iterator's state for a one-allocation typed Native entry facade.
    pub fn iterator_state<T: Clone>(&self) -> MapIterator<T, O>
    where
        O: Owner<T>,
    {
        MapIterator::new_state(self.0.owner.clone())
    }
    /// Original unsupported remove.
    pub fn remove<T>(&self, _entry: Option<&dyn Entry<T>>) -> Result<bool> {
        Err(unsupported())
    }
    /// Original unsupported removeAll; it does not inspect its argument.
    pub fn remove_all<T>(&self, _entries: Option<&dyn Collection<T>>) -> Result<bool> {
        Err(unsupported())
    }
    /// Original unsupported retainAll.
    pub fn retain_all<T>(&self, _entries: Option<&dyn Collection<T>>) -> Result<bool> {
        Err(unsupported())
    }
    /// Original unsupported toArray(), even on an empty set.
    pub fn to_array<T>(&self) -> Result<ObjectArray<T>> {
        Err(unsupported())
    }
    /// Original unsupported toArray(T[]), including a null array.
    pub fn to_array_into<A>(&self, _array: Option<&A>) -> Result<A> {
        Err(unsupported())
    }
    /// Original reverse-order Entry hash accumulation.
    pub fn hash_code<T: Clone>(&self) -> Result<i32>
    where
        O: Owner<T>,
    {
        let mut result = 0_i32;
        let mut i = self.0.owner.col_get_size().wrapping_sub(1);
        while i >= 0 {
            let key = self.0.owner.col_get_entry(i, 0)?;
            let value = self.0.owner.col_get_entry(i, 1)?;
            result = result.wrapping_add(
                object_hash(&*self.0.owner, key.as_ref())?
                    ^ object_hash(&*self.0.owner, value.as_ref())?,
            );
            i = i.wrapping_sub(1);
        }
        Ok(result)
    }
    /// Original equalsSetHelper, accepting only the actual Set capability.
    pub fn equals<T: Clone + 'static>(
        &self,
        other: Option<&dyn Set<Arc<dyn Entry<T>>>>,
    ) -> Result<bool>
    where
        O: Owner<T>,
    {
        equals_set_helper(self, other)
    }
}
impl<T: Clone + 'static, O: Owner<T>> Collection<Arc<dyn Entry<T>>> for EntrySet<O> {
    fn size(&self) -> Result<i32> {
        Ok(self.size())
    }
    fn contains(&self, entry: Option<&Arc<dyn Entry<T>>>) -> Result<bool> {
        self.contains(entry.map(AsRef::as_ref))
    }
    fn iterator(&self) -> Result<Box<dyn Cursor<Arc<dyn Entry<T>>>>> {
        Ok(Box::new(EntryCursor {
            iterator: self.iterator(),
        }))
    }
    fn contains_all(&self, other: Option<&dyn Collection<Arc<dyn Entry<T>>>>) -> Result<bool> {
        self.contains_all(other)
    }
}
impl<T: Clone + 'static, O: Owner<T>> Set<Arc<dyn Entry<T>>> for EntrySet<O> {
    fn set_identity(&self) -> usize {
        self.0.identity()
    }
}
impl<T: Clone, O: Owner<T>> BorrowedEntries<T> for EntrySet<O> {
    fn with_iterator(
        &self,
        receive: &mut dyn FnMut(&dyn BorrowedEntryCursor<T>) -> Result<bool>,
    ) -> Result<bool> {
        struct Cursor<T, O> {
            iterator: Arc<MapIterator<T, O>>,
        }
        impl<T: Clone, O: Owner<T>> BorrowedEntryCursor<T> for Cursor<T, O> {
            fn has_next(&self) -> Result<bool> {
                Ok(self.iterator.has_next())
            }
            fn with_next(
                &self,
                receive: &mut dyn FnMut(Option<&dyn Entry<T>>) -> Result<bool>,
            ) -> Result<bool> {
                let entry = self.iterator.next_entry()?;
                receive(Some(&*entry))
            }
        }
        receive(&Cursor {
            iterator: self.iterator(),
        })
    }
}

impl<O> KeySet<O> {
    /// Same original cached KeySet allocation.
    pub fn same_view(&self, other: &Self) -> bool {
        self.0.identity() == other.0.identity()
    }
    /// Original unsupported add.
    pub fn add<T>(&self, _value: Option<T>) -> Result<bool> {
        Err(unsupported())
    }
    /// Original unsupported addAll.
    pub fn add_all<T>(&self, _collection: Option<&dyn Collection<T>>) -> Result<bool> {
        Err(unsupported())
    }
    /// Original clear.
    pub fn clear<T: Clone>(&self) -> Result<()>
    where
        O: Owner<T>,
    {
        self.0.owner.col_clear()
    }
    /// Original contains.
    pub fn contains<T: Clone>(&self, value: Option<&T>) -> Result<bool>
    where
        O: Owner<T>,
    {
        Ok(self.0.owner.col_index_of_key(value)? >= 0)
    }
    /// Original containsAll, evaluating colGetMap before collection.iterator.
    pub fn contains_all<T: Clone>(&self, collection: Option<&dyn Collection<T>>) -> Result<bool>
    where
        O: Owner<T>,
    {
        contains_all_helper(Some(self.0.owner.col_get_map()?), collection)
    }
    /// Original size.
    pub fn size<T: Clone>(&self) -> i32
    where
        O: Owner<T>,
    {
        self.0.owner.col_get_size()
    }
    /// Original isEmpty.
    pub fn is_empty<T: Clone>(&self) -> bool
    where
        O: Owner<T>,
    {
        self.size() == 0
    }
    /// Original ArrayIterator(0).
    pub fn iterator<T: Clone>(&self) -> ArrayIterator<T, O>
    where
        O: Owner<T>,
    {
        ArrayIterator::new(self.0.owner.clone(), 0)
    }
    /// Original remove of the first matching key.
    pub fn remove<T: Clone>(&self, value: Option<&T>) -> Result<bool>
    where
        O: Owner<T>,
    {
        let index = self.0.owner.col_index_of_key(value)?;
        if index < 0 {
            return Ok(false);
        }
        self.0.owner.col_remove_at(index)?;
        Ok(true)
    }
    /// Original removeAllHelper.
    pub fn remove_all<T: Clone>(&self, collection: Option<&dyn Collection<T>>) -> Result<bool>
    where
        O: Owner<T>,
    {
        remove_all_helper(Some(self.0.owner.col_get_map()?), collection)
    }
    /// Original retainAllHelper.
    pub fn retain_all<T: Clone>(&self, collection: Option<&dyn Collection<T>>) -> Result<bool>
    where
        O: Owner<T>,
    {
        retain_all_helper(Some(self.0.owner.col_get_map()?), collection)
    }
    /// Original toArrayHelper(0), always a fresh Object[].
    pub fn to_array<T: Clone>(&self) -> Result<ObjectArray<T>>
    where
        O: Owner<T>,
    {
        to_array_helper(&*self.0.owner, 0)
    }
    /// The same toArrayHelper(0), with its actual Native result allocation.
    /// The destination is allocated before any live getter, not copied from
    /// another complete temporary array after the operation.
    pub fn to_array_with<T: Clone, A: TypedArray<T>>(
        &self,
        allocate: impl FnOnce(i32) -> Result<A>,
    ) -> Result<A>
    where
        O: Owner<T>,
    {
        to_array_with_helper(&*self.0.owner, 0, allocate)
    }
    /// Original typed toArrayHelper(array, 0).
    pub fn to_array_into<T: Clone, A: TypedArray<T>>(&self, array: Option<&A>) -> Result<A>
    where
        O: Owner<T>,
    {
        to_array_into_helper(&*self.0.owner, array, 0)
    }
    /// Original equalsSetHelper.
    pub fn equals<T: Clone + 'static>(&self, other: Option<&dyn Set<T>>) -> Result<bool>
    where
        O: Owner<T>,
    {
        equals_set_helper(self, other)
    }
    /// Original reverse-order key hashes, with no virtual call for null.
    pub fn hash_code<T: Clone>(&self) -> Result<i32>
    where
        O: Owner<T>,
    {
        let mut result = 0_i32;
        let mut i = self.0.owner.col_get_size().wrapping_sub(1);
        while i >= 0 {
            let value = self.0.owner.col_get_entry(i, 0)?;
            result = result.wrapping_add(object_hash(&*self.0.owner, value.as_ref())?);
            i = i.wrapping_sub(1);
        }
        Ok(result)
    }
}
impl<T: Clone + 'static, O: Owner<T>> Collection<T> for KeySet<O> {
    fn size(&self) -> Result<i32> {
        Ok(self.size())
    }
    fn contains(&self, value: Option<&T>) -> Result<bool> {
        self.contains(value)
    }
    fn iterator(&self) -> Result<Box<dyn Cursor<T>>> {
        Ok(Box::new(self.iterator()))
    }
    fn contains_all(&self, collection: Option<&dyn Collection<T>>) -> Result<bool> {
        self.contains_all(collection)
    }
}
impl<T: Clone + 'static, O: Owner<T>> Set<T> for KeySet<O> {
    fn set_identity(&self) -> usize {
        self.0.identity()
    }
}

impl<O> ValuesCollection<O> {
    /// Same original cached ValuesCollection allocation.
    pub fn same_view(&self, other: &Self) -> bool {
        self.0.identity() == other.0.identity()
    }
    /// Original unsupported add.
    pub fn add<T>(&self, _value: Option<T>) -> Result<bool> {
        Err(unsupported())
    }
    /// Original unsupported addAll.
    pub fn add_all<T>(&self, _collection: Option<&dyn Collection<T>>) -> Result<bool> {
        Err(unsupported())
    }
    /// Original clear.
    pub fn clear<T: Clone>(&self) -> Result<()>
    where
        O: Owner<T>,
    {
        self.0.owner.col_clear()
    }
    /// Original contains.
    pub fn contains<T: Clone>(&self, value: Option<&T>) -> Result<bool>
    where
        O: Owner<T>,
    {
        Ok(self.0.owner.col_index_of_value(value)? >= 0)
    }
    /// Original containsAll.
    pub fn contains_all<T: Clone>(&self, collection: Option<&dyn Collection<T>>) -> Result<bool>
    where
        O: Owner<T>,
    {
        let iterator = collection.ok_or_else(null_pointer)?.iterator()?;
        while iterator.has_next()? {
            let value = iterator.next()?;
            if !self.contains(value.as_ref())? {
                return Ok(false);
            }
        }
        Ok(true)
    }
    /// Original size.
    pub fn size<T: Clone>(&self) -> i32
    where
        O: Owner<T>,
    {
        self.0.owner.col_get_size()
    }
    /// Original isEmpty.
    pub fn is_empty<T: Clone>(&self) -> bool
    where
        O: Owner<T>,
    {
        self.size() == 0
    }
    /// Original ArrayIterator(1).
    pub fn iterator<T: Clone>(&self) -> ArrayIterator<T, O>
    where
        O: Owner<T>,
    {
        ArrayIterator::new(self.0.owner.clone(), 1)
    }
    /// Original remove of the first matching value.
    pub fn remove<T: Clone>(&self, value: Option<&T>) -> Result<bool>
    where
        O: Owner<T>,
    {
        let index = self.0.owner.col_index_of_value(value)?;
        if index < 0 {
            return Ok(false);
        }
        self.0.owner.col_remove_at(index)?;
        Ok(true)
    }
    fn filter<T: Clone>(&self, collection: Option<&dyn Collection<T>>, retain: bool) -> Result<bool>
    where
        O: Owner<T>,
    {
        let mut n = self.0.owner.col_get_size();
        let mut changed = false;
        let mut i = 0_i32;
        while i < n {
            let value = self.0.owner.col_get_entry(i, 1)?;
            if collection
                .ok_or_else(null_pointer)?
                .contains(value.as_ref())?
                != retain
            {
                self.0.owner.col_remove_at(i)?;
                i = i.wrapping_sub(1);
                n = n.wrapping_sub(1);
                changed = true;
            }
            i = i.wrapping_add(1);
        }
        Ok(changed)
    }
    /// Original removeAll with its captured bound and partial-removal prefix.
    pub fn remove_all<T: Clone>(&self, collection: Option<&dyn Collection<T>>) -> Result<bool>
    where
        O: Owner<T>,
    {
        self.filter(collection, false)
    }
    /// Original retainAll.
    pub fn retain_all<T: Clone>(&self, collection: Option<&dyn Collection<T>>) -> Result<bool>
    where
        O: Owner<T>,
    {
        self.filter(collection, true)
    }
    /// Original toArrayHelper(1).
    pub fn to_array<T: Clone>(&self) -> Result<ObjectArray<T>>
    where
        O: Owner<T>,
    {
        to_array_helper(&*self.0.owner, 1)
    }
    /// Original typed toArrayHelper(array, 1).
    pub fn to_array_into<T: Clone, A: TypedArray<T>>(&self, array: Option<&A>) -> Result<A>
    where
        O: Owner<T>,
    {
        to_array_into_helper(&*self.0.owner, array, 1)
    }
}
impl<T: Clone + 'static, O: Owner<T>> Collection<T> for ValuesCollection<O> {
    fn size(&self) -> Result<i32> {
        Ok(self.size())
    }
    fn contains(&self, value: Option<&T>) -> Result<bool> {
        self.contains(value)
    }
    fn iterator(&self) -> Result<Box<dyn Cursor<T>>> {
        Ok(Box::new(self.iterator()))
    }
    fn contains_all(&self, collection: Option<&dyn Collection<T>>) -> Result<bool> {
        self.contains_all(collection)
    }
}
/// Original containsAllHelper; a null map is dereferenced only on an actual element.
pub fn contains_all_helper<T>(
    map: Option<&dyn MapAccess<T>>,
    collection: Option<&dyn Collection<T>>,
) -> Result<bool> {
    let iterator = collection.ok_or_else(null_pointer)?.iterator()?;
    while iterator.has_next()? {
        let key = iterator.next()?;
        if !map.ok_or_else(null_pointer)?.contains_key(key.as_ref())? {
            return Ok(false);
        }
    }
    Ok(true)
}
/// Original removeAllHelper; Map.size happens before collection.iterator.
pub fn remove_all_helper<T>(
    map: Option<&dyn MapAccess<T>>,
    collection: Option<&dyn Collection<T>>,
) -> Result<bool> {
    let map = map.ok_or_else(null_pointer)?;
    let before = map.map_size()?;
    let iterator = collection.ok_or_else(null_pointer)?.iterator()?;
    while iterator.has_next()? {
        let key = iterator.next()?;
        drop(map.remove_key(key.as_ref())?);
    }
    Ok(before != map.map_size()?)
}
/// Original retainAllHelper uses the same Map keySet iterator's remove.
pub fn retain_all_helper<T>(
    map: Option<&dyn MapAccess<T>>,
    collection: Option<&dyn Collection<T>>,
) -> Result<bool> {
    let map = map.ok_or_else(null_pointer)?;
    let before = map.map_size()?;
    let iterator = map.keys_iterator()?;
    while iterator.has_next()? {
        let key = iterator.next()?;
        if !collection
            .ok_or_else(null_pointer)?
            .contains(key.as_ref())?
        {
            iterator.remove()?;
        }
    }
    Ok(before != map.map_size()?)
}

/// Same original typed array. Clone retains the array, allocation preserves its
/// declared component type, and store enforces that producer's real ArrayStore
/// contract. These are array-owner operations, never collection/object callbacks.
pub trait TypedArray<T>: Clone {
    /// Original fixed array length.
    fn len(&self) -> i32;
    /// Array.newInstance of THIS array's declared component type.
    fn new_same_component(&self, length: i32) -> Result<Self>;
    /// Actual array store; preserves a successful prefix on a later bad element.
    /// Implementations release displaced objects after their data loans end.
    fn store(&self, index: i32, value: Option<T>) -> Result<()>;
}
/// cells / external hold / same original Object[] storage / last same-array handle.
/// Its nullable elements are member holds ending at overwrite or array destruction.
/// The fixed Box prevents a facade from changing the array's original length.
pub struct ObjectArray<T> {
    cells: Arc<Mutex<Box<[Option<T>]>>>,
}
impl<T> Clone for ObjectArray<T> {
    fn clone(&self) -> Self {
        Self {
            cells: self.cells.clone(),
        }
    }
}
fn array_bounds(length: usize, index: i32) -> CallbackFailure {
    native_throwable_sdk::array_index_out_of_bounds_message(Some(
        &format!("length={length}; index={index}")
            .encode_utf16()
            .collect::<Vec<_>>(),
    ))
}
impl<T: Clone> ObjectArray<T> {
    /// Original new Object[length], including negative length and allocation failures.
    pub fn new(length: i32) -> Result<Self> {
        if length < 0 {
            return Err(native_throwable_sdk::negative_array_size_message(Some(
                &length.to_string().encode_utf16().collect::<Vec<_>>(),
            )));
        }
        let mut cells = Vec::new();
        cells
            .try_reserve_exact(length as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        cells.resize_with(length as usize, || None);
        Ok(Self {
            cells: Arc::new(Mutex::new(cells.into_boxed_slice())),
        })
    }
    /// Actual array element, retaining the same object.
    pub fn get(&self, index: i32) -> Result<Option<T>> {
        let (value, length) = {
            let cells = lock(&self.cells);
            (cells.get(index as usize).cloned(), cells.len())
        };
        value.ok_or_else(|| array_bounds(length, index))
    }
    /// Same actual Object[] allocation.
    pub fn same_array(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.cells, &other.cells)
    }
}
impl<T: Clone> TypedArray<T> for ObjectArray<T> {
    fn len(&self) -> i32 {
        lock(&self.cells).len() as i32
    }
    fn new_same_component(&self, length: i32) -> Result<Self> {
        Self::new(length)
    }
    fn store(&self, index: i32, value: Option<T>) -> Result<()> {
        let old = {
            let mut cells = lock(&self.cells);
            let length = cells.len();
            let Some(target) = cells.get_mut(index as usize) else {
                drop(cells);
                return Err(array_bounds(length, index));
            };
            std::mem::replace(target, value)
        };
        drop(old);
        Ok(())
    }
}
/// Original toArrayHelper(offset), allocating the entire result before any getter.
pub fn to_array_helper<T: Clone, O: Owner<T>>(owner: &O, offset: i32) -> Result<ObjectArray<T>> {
    to_array_with_helper(owner, offset, ObjectArray::new)
}
/// Original toArrayHelper stores directly in the actual Native result array.
pub fn to_array_with_helper<T: Clone, O: Owner<T>, A: TypedArray<T>>(
    owner: &O,
    offset: i32,
    allocate: impl FnOnce(i32) -> Result<A>,
) -> Result<A> {
    let n = owner.col_get_size();
    let result = allocate(n)?;
    for i in 0..n {
        result.store(i, owner.col_get_entry(i, offset)?)?;
    }
    Ok(result)
}
/// Original typed toArrayHelper, preserving array identity and component checks.
pub fn to_array_into_helper<T: Clone, O: Owner<T>, A: TypedArray<T>>(
    owner: &O,
    array: Option<&A>,
    offset: i32,
) -> Result<A> {
    let n = owner.col_get_size();
    let array = array.ok_or_else(null_pointer)?;
    let result = if array.len() < n {
        array.new_same_component(n)?
    } else {
        array.clone()
    };
    for i in 0..n {
        result.store(i, owner.col_get_entry(i, offset)?)?;
    }
    if result.len() > n {
        result.store(n, None)?;
    }
    Ok(result)
}
/// Original equalsSetHelper: same object first, then Set class fact and the exact
/// size/containsAll try block. Only producer-declared NPE/ClassCast are swallowed.
pub fn equals_set_helper<T>(set: &dyn Set<T>, other: Option<&dyn Set<T>>) -> Result<bool> {
    let Some(other) = other else {
        return Ok(false);
    };
    if set.set_identity() == other.set_identity() {
        return Ok(true);
    }
    let compared = (|| Ok(set.size()? == other.size()? && set.contains_all(Some(other))?))();
    match compared {
        Err(error)
            if native_throwable_sdk::has_catch_membership(
                &error,
                native_throwable_sdk::CatchMembership::NullPointer,
            ) || native_throwable_sdk::has_catch_membership(
                &error,
                native_throwable_sdk::CatchMembership::ClassCast,
            ) =>
        {
            Ok(false)
        }
        result => result,
    }
}
