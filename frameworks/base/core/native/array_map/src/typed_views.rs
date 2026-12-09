// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Typed loans over the one Frame MapCollections engine. Generic code here
//! only transports the actual K/V; iteration/mutation algorithms stay there.
use super::{
    collection_owner::{Member, Role, ViewOwner},
    element::Result,
    owner_map::{input, output},
};
use native_array_map_sdk::{MapCompare, MapData, MapHash, MapKey, MapText};
use crate::native_map_collections::{self as c, Collection, Cursor, Entry as SameEntry, Set, TypedArray};
use std::{marker::PhantomData, sync::Arc};

fn member<T: MapData>(value: Option<&T>, role: Role) -> Result<Option<Member>> {
    Ok(input(value)?.map(|value| Member { value, role }))
}
fn value<T: MapData>(member: Option<Member>) -> Result<Option<T>> {
    output(member.map(|member| member.value))
}

struct CollectionLoan<'a, T> {
    source: &'a dyn Collection<T>,
    role: Role,
}
struct CursorLoan<T> {
    source: Box<dyn Cursor<T>>,
    role: Role,
}
impl<T: MapData + 'static> Cursor<Member> for CursorLoan<T> {
    fn has_next(&self) -> Result<bool> {
        self.source.has_next()
    }
    fn next(&self) -> Result<Option<Member>> {
        member(self.source.next()?.as_ref(), self.role)
    }
    fn remove(&self) -> Result<()> {
        self.source.remove()
    }
}
impl<T: MapData + 'static> Collection<Member> for CollectionLoan<'_, T> {
    fn size(&self) -> Result<i32> {
        self.source.size()
    }
    fn contains(&self, item: Option<&Member>) -> Result<bool> {
        self.source.contains(value::<T>(item.cloned())?.as_ref())
    }
    fn iterator(&self) -> Result<Box<dyn Cursor<Member>>> {
        Ok(Box::new(CursorLoan {
            source: self.source.iterator()?,
            role: self.role,
        }))
    }
}
struct SetLoan<'a, T> {
    source: &'a dyn Set<T>,
    role: Role,
}
impl<T: MapData + 'static> Collection<Member> for SetLoan<'_, T> {
    fn size(&self) -> Result<i32> {
        self.source.size()
    }
    fn contains(&self, item: Option<&Member>) -> Result<bool> {
        self.source.contains(value::<T>(item.cloned())?.as_ref())
    }
    fn iterator(&self) -> Result<Box<dyn Cursor<Member>>> {
        Ok(Box::new(CursorLoan {
            source: self.source.iterator()?,
            role: self.role,
        }))
    }
}
impl<T: MapData + 'static> Set<Member> for SetLoan<'_, T> {
    fn set_identity(&self) -> usize {
        self.source.set_identity()
    }
}

/// One original live key/value iterator, retaining the same Map and field owner.
pub struct ArrayIterator<T> {
    raw: c::ArrayIterator<Member, ViewOwner>,
    _type: PhantomData<(T, fn(T) -> T)>,
}
impl<T: MapData> Cursor<T> for ArrayIterator<T> {
    fn has_next(&self) -> Result<bool> {
        self.raw.has_next()
    }
    fn next(&self) -> Result<Option<T>> {
        value(self.raw.next()?)
    }
    fn remove(&self) -> Result<()> {
        self.raw.remove()
    }
}

/// Original cached key view and the same full Map owner.
pub struct KeySet<K, V> {
    raw: c::KeySet<ViewOwner>,
    _types: PhantomData<(K, V, fn(K, V) -> (K, V))>,
}
impl<K, V> Clone for KeySet<K, V> {
    fn clone(&self) -> Self {
        Self {
            raw: self.raw.clone(),
            _types: PhantomData,
        }
    }
}
impl<K: MapKey, V: MapData> KeySet<K, V> {
    pub(super) fn new(owner: &Arc<ViewOwner>) -> Result<Self> {
        Ok(Self {
            raw: owner.key_set()?,
            _types: PhantomData,
        })
    }
    /// Tests whether two retained facades address the same original cached view.
    pub fn same_view(&self, other: &Self) -> bool {
        self.raw.same_view(&other.raw)
    }
    /// Returns the current live entry count.
    pub fn size(&self) -> i32 {
        self.raw.size::<Member>()
    }
    /// Tests whether the live view has no entries.
    pub fn is_empty(&self) -> bool {
        self.raw.is_empty::<Member>()
    }
    /// Clears the same backing map and retires members outside its data guard.
    pub fn clear(&self) -> Result<()> {
        self.raw.clear::<Member>()
    }
    /// Returns the original unsupported-operation failure for a single view insertion.
    pub fn add(&self, item: Option<K>) -> Result<bool> {
        self.raw.add(item)
    }
    /// Runs this view’s original addAll operation and supported-operation checks.
    pub fn add_all(&self, items: Option<&dyn Collection<K>>) -> Result<bool> {
        self.raw.add_all(items)
    }
    /// Tests a nullable element or entry using its original receiver-directed comparison.
    pub fn contains(&self, item: Option<&K>) -> Result<bool> {
        self.raw.contains(member(item, Role::Key)?.as_ref())
    }
    /// Runs the original remove operation on the same live view or iterator.
    pub fn remove(&self, item: Option<&K>) -> Result<bool> {
        self.raw.remove(member(item, Role::Key)?.as_ref())
    }
    /// Creates the original live iterator retaining this same map.
    pub fn iterator(&self) -> ArrayIterator<K> {
        ArrayIterator {
            raw: self.raw.iterator(),
            _type: PhantomData,
        }
    }
    /// Computes the original sum of actual entry or element hashes.
    pub fn hash_code(&self) -> Result<i32> {
        self.raw.hash_code::<Member>()
    }
    /// Allocates the original result array before reading each live element.
    pub fn to_array(&self) -> Result<Array<K>> {
        Ok(Array {
            raw: self.raw.to_array()?,
            _type: PhantomData,
        })
    }
    /// Uses the supplied actual array, preserving allocation and store checks.
    pub fn to_array_into<A: TypedArray<K>>(&self, array: Option<&A>) -> Result<A> {
        let array = array.map(|array| ArrayLoan::<K, A> {
            array: array.clone(),
            _type: PhantomData,
        });
        self.raw
            .to_array_into(array.as_ref())
            .map(|array| array.array)
    }
}
impl<K: MapKey + 'static, V: MapData> KeySet<K, V> {
    /// Tests all supplied elements or entries using the original live operations.
    pub fn contains_all(&self, items: Option<&dyn Collection<K>>) -> Result<bool> {
        let items = items.map(|source| CollectionLoan {
            source,
            role: Role::Key,
        });
        self.raw
            .contains_all(items.as_ref().map(|items| items as &dyn Collection<Member>))
    }
    /// Runs this view’s original removeAll operation and supported-operation checks.
    pub fn remove_all(&self, items: Option<&dyn Collection<K>>) -> Result<bool> {
        let items = items.map(|source| CollectionLoan {
            source,
            role: Role::Key,
        });
        self.raw
            .remove_all(items.as_ref().map(|items| items as &dyn Collection<Member>))
    }
    /// Runs this view’s original retainAll operation and supported-operation checks.
    pub fn retain_all(&self, items: Option<&dyn Collection<K>>) -> Result<bool> {
        let items = items.map(|source| CollectionLoan {
            source,
            role: Role::Key,
        });
        self.raw
            .retain_all(items.as_ref().map(|items| items as &dyn Collection<Member>))
    }
    /// Runs the original equality operation, including its nullable and failure behavior.
    pub fn equals(&self, other: Option<&dyn Set<K>>) -> Result<bool> {
        let other = other.map(|source| SetLoan {
            source,
            role: Role::Key,
        });
        self.raw
            .equals(other.as_ref().map(|other| other as &dyn Set<Member>))
    }
}
impl<K: MapKey + 'static, V: MapData> Collection<K> for KeySet<K, V> {
    fn size(&self) -> Result<i32> {
        Ok(self.size())
    }
    fn contains(&self, item: Option<&K>) -> Result<bool> {
        self.contains(item)
    }
    fn iterator(&self) -> Result<Box<dyn Cursor<K>>> {
        Ok(Box::new(self.iterator()))
    }
    fn contains_all(&self, items: Option<&dyn Collection<K>>) -> Result<bool> {
        self.contains_all(items)
    }
}
impl<K: MapKey + 'static, V: MapData> Set<K> for KeySet<K, V> {
    fn set_identity(&self) -> usize {
        Set::<Member>::set_identity(&self.raw)
    }
}

/// Original cached values view, without a mandatory value method table.
pub struct Values<K, V> {
    raw: c::ValuesCollection<ViewOwner>,
    owner: Arc<ViewOwner>,
    _types: PhantomData<(K, V, fn(K, V) -> (K, V))>,
}
impl<K, V> Clone for Values<K, V> {
    fn clone(&self) -> Self {
        Self {
            raw: self.raw.clone(),
            owner: self.owner.clone(),
            _types: PhantomData,
        }
    }
}
impl<K: MapKey, V: MapData> Values<K, V> {
    pub(super) fn new(owner: &Arc<ViewOwner>) -> Result<Self> {
        Ok(Self {
            raw: owner.values()?,
            owner: owner.clone(),
            _types: PhantomData,
        })
    }
    /// Tests whether two retained facades address the same original cached view.
    pub fn same_view(&self, other: &Self) -> bool {
        self.raw.same_view(&other.raw)
    }
    /// Returns the current live entry count.
    pub fn size(&self) -> i32 {
        self.raw.size::<Member>()
    }
    /// Tests whether the live view has no entries.
    pub fn is_empty(&self) -> bool {
        self.raw.is_empty::<Member>()
    }
    /// Clears the same backing map and retires members outside its data guard.
    pub fn clear(&self) -> Result<()> {
        self.raw.clear::<Member>()
    }
    /// Returns the original unsupported-operation failure for a single view insertion.
    pub fn add(&self, item: Option<V>) -> Result<bool> {
        self.raw.add(item)
    }
    /// Runs this view’s original addAll operation and supported-operation checks.
    pub fn add_all(&self, items: Option<&dyn Collection<V>>) -> Result<bool> {
        self.raw.add_all(items)
    }
    /// Creates the original live iterator retaining this same map.
    pub fn iterator(&self) -> ArrayIterator<V> {
        ArrayIterator {
            raw: self.raw.iterator(),
            _type: PhantomData,
        }
    }
    /// Allocates the original result array before reading each live element.
    pub fn to_array(&self) -> Result<Array<V>> {
        Ok(Array {
            raw: self.raw.to_array()?,
            _type: PhantomData,
        })
    }
    /// Uses the supplied actual array, preserving allocation and store checks.
    pub fn to_array_into<A: TypedArray<V>>(&self, array: Option<&A>) -> Result<A> {
        let array = array.map(|array| ArrayLoan::<V, A> {
            array: array.clone(),
            _type: PhantomData,
        });
        self.raw
            .to_array_into(array.as_ref())
            .map(|array| array.array)
    }
}
impl<K: MapKey, V: MapCompare> Values<K, V> {
    /// Tests a nullable element or entry using its original receiver-directed comparison.
    pub fn contains(&self, item: Option<&V>) -> Result<bool> {
        self.owner.compare(V::equals_plan());
        self.raw.contains(member(item, Role::Value)?.as_ref())
    }
    /// Runs the original remove operation on the same live view or iterator.
    pub fn remove(&self, item: Option<&V>) -> Result<bool> {
        self.owner.compare(V::equals_plan());
        self.raw.remove(member(item, Role::Value)?.as_ref())
    }
}
impl<K: MapKey, V: MapCompare + 'static> Values<K, V> {
    /// Tests all supplied elements or entries using the original live operations.
    pub fn contains_all(&self, items: Option<&dyn Collection<V>>) -> Result<bool> {
        self.owner.compare(V::equals_plan());
        let items = items.map(|source| CollectionLoan {
            source,
            role: Role::Value,
        });
        self.raw
            .contains_all(items.as_ref().map(|items| items as &dyn Collection<Member>))
    }
    /// Runs this view’s original removeAll operation and supported-operation checks.
    pub fn remove_all(&self, items: Option<&dyn Collection<V>>) -> Result<bool> {
        self.owner.compare(V::equals_plan());
        let items = items.map(|source| CollectionLoan {
            source,
            role: Role::Value,
        });
        self.raw
            .remove_all(items.as_ref().map(|items| items as &dyn Collection<Member>))
    }
    /// Runs this view’s original retainAll operation and supported-operation checks.
    pub fn retain_all(&self, items: Option<&dyn Collection<V>>) -> Result<bool> {
        self.owner.compare(V::equals_plan());
        let items = items.map(|source| CollectionLoan {
            source,
            role: Role::Value,
        });
        self.raw
            .retain_all(items.as_ref().map(|items| items as &dyn Collection<Member>))
    }
}
impl<K: MapKey, V: MapCompare + 'static> Collection<V> for Values<K, V> {
    fn size(&self) -> Result<i32> {
        Ok(self.size())
    }
    fn contains(&self, item: Option<&V>) -> Result<bool> {
        self.contains(item)
    }
    fn iterator(&self) -> Result<Box<dyn Cursor<V>>> {
        Ok(Box::new(self.iterator()))
    }
    fn contains_all(&self, items: Option<&dyn Collection<V>>) -> Result<bool> {
        self.contains_all(items)
    }
}

/// Native entry capability with its actual key and value types.
pub trait Entry<K, V> {
    /// Invokes this same Entry's original nullable key getter.
    fn key(&self) -> Result<Option<K>>;
    /// Invokes this same Entry's original nullable value getter.
    fn value(&self) -> Result<Option<V>>;
}
/// The real iterator/Entry loan of a same-domain Native Map implementation.
/// The next Entry and its actual source survive receive RETURN; no copied
/// entry fields or extra per-entry allocation stands in for that live object.
pub trait EntryCursor<K, V> {
    /// Invokes the original iterator's live hasNext operation.
    fn has_next(&self) -> Result<bool>;
    /// Advances once and loans the actual nullable Entry through receive RETURN.
    fn with_next(
        &self,
        receive: &mut dyn FnMut(Option<&dyn Entry<K, V>>) -> Result<bool>,
    ) -> Result<bool>;
}
/// Original entrySet().iterator() construction followed by its complete loan.
/// The actual iterator is constructed exactly once before receive and is held
/// until RETURN, including all user getters/failures and receiver reentry.
pub trait Entries<K, V> {
    /// Constructs the real iterator once and retains it through receive RETURN.
    fn with_iterator(
        &self,
        receive: &mut dyn FnMut(&dyn EntryCursor<K, V>) -> Result<bool>,
    ) -> Result<bool>;
}
/// Positive real Set capability for equality against another Native entry set.
pub trait EntrySetSource<K, V>: Entries<K, V> {
    /// Reads the original set's current live size.
    fn size(&self) -> Result<i32>;
    /// Same live Set allocation; meaningful only while both sets are retained.
    fn identity(&self) -> usize;
}
pub(super) struct EntriesLoan<'a, K, V> {
    pub source: &'a dyn Entries<K, V>,
}
impl<K: MapData, V: MapData> c::BorrowedEntries<Member> for EntriesLoan<'_, K, V> {
    fn with_iterator(
        &self,
        receive: &mut dyn FnMut(&dyn c::BorrowedEntryCursor<Member>) -> Result<bool>,
    ) -> Result<bool> {
        struct CursorLoan<'a, K, V> {
            source: &'a dyn EntryCursor<K, V>,
        }
        impl<K: MapData, V: MapData> c::BorrowedEntryCursor<Member> for CursorLoan<'_, K, V> {
            fn has_next(&self) -> Result<bool> {
                self.source.has_next()
            }
            fn with_next(
                &self,
                receive: &mut dyn FnMut(Option<&dyn SameEntry<Member>>) -> Result<bool>,
            ) -> Result<bool> {
                self.source.with_next(&mut |entry| {
                    let entry = entry.map(|entry| EntryLoan { entry });
                    receive(entry.as_ref().map(|entry| entry as &dyn SameEntry<Member>))
                })
            }
        }
        self.source
            .with_iterator(&mut |source| receive(&CursorLoan { source }))
    }
}
struct EntryLoan<'a, K, V> {
    entry: &'a dyn Entry<K, V>,
}
impl<K: MapData, V: MapData> SameEntry<Member> for EntryLoan<'_, K, V> {
    fn key(&self) -> Result<Option<Member>> {
        member(self.entry.key()?.as_ref(), Role::Key)
    }
    fn value(&self) -> Result<Option<Member>> {
        member(self.entry.value()?.as_ref(), Role::Value)
    }
}
struct SameEntryLoan<'a, T> {
    entry: &'a dyn SameEntry<T>,
}
struct SameEntriesLoan<'a, T> {
    source: &'a dyn Collection<Arc<dyn SameEntry<T>>>,
}
impl<T: MapData + 'static> c::BorrowedEntries<Member> for SameEntriesLoan<'_, T> {
    fn with_iterator(
        &self,
        receive: &mut dyn FnMut(&dyn c::BorrowedEntryCursor<Member>) -> Result<bool>,
    ) -> Result<bool> {
        struct IteratorLoan<'a, T> {
            source: &'a dyn Cursor<Arc<dyn SameEntry<T>>>,
        }
        impl<T: MapData + 'static> c::BorrowedEntryCursor<Member> for IteratorLoan<'_, T> {
            fn has_next(&self) -> Result<bool> {
                self.source.has_next()
            }
            fn with_next(
                &self,
                receive: &mut dyn FnMut(Option<&dyn SameEntry<Member>>) -> Result<bool>,
            ) -> Result<bool> {
                let entry = self.source.next()?;
                let entry = entry.as_deref().map(|entry| SameEntryLoan { entry });
                receive(entry.as_ref().map(|entry| entry as &dyn SameEntry<Member>))
            }
        }
        let iterator = self.source.iterator()?;
        receive(&IteratorLoan { source: &*iterator })
    }
}
impl<T: MapData> SameEntry<Member> for SameEntryLoan<'_, T> {
    fn key(&self) -> Result<Option<Member>> {
        member(self.entry.key()?.as_ref(), Role::Key)
    }
    fn value(&self) -> Result<Option<Member>> {
        member(self.entry.value()?.as_ref(), Role::Value)
    }
}
/// The same single original Entry object is advanced and returned by nextEntry.
pub struct MapIterator<K, V> {
    raw: c::MapIterator<Member, ViewOwner>,
    owner: Arc<ViewOwner>,
    _types: PhantomData<(K, V, fn(K, V) -> (K, V))>,
}
impl<K: MapKey, V: MapData> MapIterator<K, V> {
    /// Tests the original iterator cursor against its captured end position.
    pub fn has_next(&self) -> bool {
        self.raw.has_next()
    }
    /// Advances and returns this same original iterator/Entry allocation.
    pub fn next_entry(self: &Arc<Self>) -> Result<Arc<Self>> {
        self.raw.advance()?;
        Ok(self.clone())
    }
    /// Runs the original remove operation on the same live view or iterator.
    pub fn remove(&self) -> Result<()> {
        self.raw.remove()
    }
    /// Replaces this live Entry’s value and returns the displaced member.
    pub fn set_value(&self, item: Option<V>) -> Result<Option<V>> {
        value(self.raw.set_value(member(item.as_ref(), Role::Value)?)?)
    }
}
impl<K: MapKey, V: MapData> Entry<K, V> for MapIterator<K, V> {
    fn key(&self) -> Result<Option<K>> {
        value(self.raw.key()?)
    }
    fn value(&self) -> Result<Option<V>> {
        value(self.raw.value()?)
    }
}
impl<T: MapKey> SameEntry<T> for MapIterator<T, T> {
    fn key(&self) -> Result<Option<T>> {
        value(self.raw.key()?)
    }
    fn value(&self) -> Result<Option<T>> {
        value(self.raw.value()?)
    }
}
impl<K: MapKey, V: MapCompare> MapIterator<K, V> {
    /// Compares against another actual same-domain Entry using its live getters.
    pub fn equals_entry(&self, other: Option<&dyn Entry<K, V>>) -> Result<bool> {
        self.owner.compare(V::equals_plan());
        let other = other.map(|entry| EntryLoan { entry });
        self.raw
            .equals(other.as_ref().map(|entry| entry as &dyn SameEntry<Member>))
    }
}
impl<T: MapKey + MapCompare> MapIterator<T, T> {
    /// Runs the original equality operation, including its nullable and failure behavior.
    pub fn equals(&self, other: Option<&dyn SameEntry<T>>) -> Result<bool> {
        self.owner.compare(T::equals_plan());
        let other = other.map(|entry| SameEntryLoan { entry });
        self.raw
            .equals(other.as_ref().map(|entry| entry as &dyn SameEntry<Member>))
    }
}
impl<K: MapKey, V: MapHash> MapIterator<K, V> {
    /// Computes the original sum of actual entry or element hashes.
    pub fn hash_code(&self) -> Result<i32> {
        self.owner.hash(V::hash_plan());
        self.raw.hash_code()
    }
}
impl<K: MapKey + MapText, V: MapText> MapIterator<K, V> {
    /// Formats live entries using the explicitly requested Native text operations.
    pub fn to_string(&self) -> Result<Vec<u16>> {
        self.owner.text(K::text_plan(), V::text_plan());
        self.raw.to_string()
    }
}
/// Original cached EntrySet; capabilities are bound at each operation, not ctor.
pub struct EntrySet<K, V> {
    raw: c::EntrySet<ViewOwner>,
    owner: Arc<ViewOwner>,
    _types: PhantomData<(K, V, fn(K, V) -> (K, V))>,
}
impl<K, V> Clone for EntrySet<K, V> {
    fn clone(&self) -> Self {
        Self {
            raw: self.raw.clone(),
            owner: self.owner.clone(),
            _types: PhantomData,
        }
    }
}
impl<K: MapKey, V: MapData> EntrySet<K, V> {
    pub(super) fn new(owner: &Arc<ViewOwner>) -> Result<Self> {
        Ok(Self {
            raw: owner.entry_set()?,
            owner: owner.clone(),
            _types: PhantomData,
        })
    }
    /// Tests whether two retained facades address the same original cached view.
    pub fn same_view(&self, other: &Self) -> bool {
        self.raw.same_view(&other.raw)
    }
    /// Returns the current live entry count.
    pub fn size(&self) -> i32 {
        self.raw.size::<Member>()
    }
    /// Tests whether the live view has no entries.
    pub fn is_empty(&self) -> bool {
        self.raw.is_empty::<Member>()
    }
    /// Clears the same backing map and retires members outside its data guard.
    pub fn clear(&self) -> Result<()> {
        self.raw.clear::<Member>()
    }
    /// Creates the original live iterator retaining this same map.
    pub fn iterator(&self) -> Arc<MapIterator<K, V>> {
        Arc::new(MapIterator {
            raw: self.raw.iterator_state(),
            owner: self.owner.clone(),
            _types: PhantomData,
        })
    }
    /// Returns the original unsupported-operation failure for a single view insertion.
    pub fn add<T>(&self, entry: Option<&dyn SameEntry<T>>) -> Result<bool> {
        self.raw.add(entry)
    }
    /// Runs the original remove operation on the same live view or iterator.
    pub fn remove<T>(&self, entry: Option<&dyn SameEntry<T>>) -> Result<bool> {
        self.raw.remove(entry)
    }
    /// Runs this view’s original removeAll operation and supported-operation checks.
    pub fn remove_all<T>(&self, entries: Option<&dyn Collection<T>>) -> Result<bool> {
        self.raw.remove_all(entries)
    }
    /// Runs this view’s original retainAll operation and supported-operation checks.
    pub fn retain_all<T>(&self, entries: Option<&dyn Collection<T>>) -> Result<bool> {
        self.raw.retain_all(entries)
    }
    /// Allocates the original result array before reading each live element.
    pub fn to_array<T>(&self) -> Result<c::ObjectArray<T>> {
        self.raw.to_array()
    }
    /// Uses the supplied actual array, preserving allocation and store checks.
    pub fn to_array_into<A>(&self, array: Option<&A>) -> Result<A> {
        self.raw.to_array_into(array)
    }
}
impl<K: MapKey, V: MapCompare> EntrySet<K, V> {
    /// Tests another actual Entry using its separate live key and value getters.
    pub fn contains_entry(&self, entry: Option<&dyn Entry<K, V>>) -> Result<bool> {
        self.owner.compare(V::equals_plan());
        let entry = entry.map(|entry| EntryLoan { entry });
        self.raw
            .contains(entry.as_ref().map(|entry| entry as &dyn SameEntry<Member>))
    }
    /// Tests entries through the original iterator and getter order.
    pub fn contains_all_entries(&self, source: Option<&dyn Entries<K, V>>) -> Result<bool> {
        self.owner.compare(V::equals_plan());
        let source = source.map(|source| EntriesLoan { source });
        self.raw.contains_all_borrowed(
            source
                .as_ref()
                .map(|source| source as &dyn c::BorrowedEntries<Member>),
        )
    }
    /// Runs original Set equality against another positive actual entry set.
    pub fn equals_entries(&self, source: Option<&dyn EntrySetSource<K, V>>) -> Result<bool> {
        let Some(source)=source else{return Ok(false);};
        if self.set_identity() == source.identity() {
            return Ok(true);
        }
        let result =
            (|| Ok(self.size() == source.size()? && self.contains_all_entries(Some(source))?))();
        catch_equals(result)
    }
}
fn catch_equals(result: Result<bool>) -> Result<bool> {
    match result {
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
impl<K: MapKey, V: MapData> EntrySet<K, V> {
    /// Adds entries using the original iterator and separate getter order.
    pub fn add_all_entries(&self, source: Option<&dyn Entries<K, V>>) -> Result<bool> {
        let source = source.map(|source| EntriesLoan { source });
        self.raw.add_all_borrowed(
            source
                .as_ref()
                .map(|source| source as &dyn c::BorrowedEntries<Member>),
        )
    }
    fn set_identity(&self) -> usize {
        Set::<Arc<dyn SameEntry<Member>>>::set_identity(&self.raw)
    }
}
impl<K: MapKey, V: MapData> Entries<K, V> for EntrySet<K, V> {
    fn with_iterator(
        &self,
        receive: &mut dyn FnMut(&dyn EntryCursor<K, V>) -> Result<bool>,
    ) -> Result<bool> {
        struct Cursor<K, V> {
            iterator: Arc<MapIterator<K, V>>,
        }
        impl<K: MapKey, V: MapData> EntryCursor<K, V> for Cursor<K, V> {
            fn has_next(&self) -> Result<bool> {
                Ok(self.iterator.has_next())
            }
            fn with_next(
                &self,
                receive: &mut dyn FnMut(Option<&dyn Entry<K, V>>) -> Result<bool>,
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
impl<K: MapKey, V: MapData> EntrySetSource<K, V> for EntrySet<K, V> {
    fn size(&self) -> Result<i32> {
        Ok(self.size())
    }
    fn identity(&self) -> usize {
        self.set_identity()
    }
}
impl<T: MapKey + MapCompare> EntrySet<T, T> {
    /// Tests a nullable element or entry using its original receiver-directed comparison.
    pub fn contains(&self, entry: Option<&dyn SameEntry<T>>) -> Result<bool> {
        self.owner.compare(T::equals_plan());
        let entry = entry.map(|entry| SameEntryLoan { entry });
        self.raw
            .contains(entry.as_ref().map(|entry| entry as &dyn SameEntry<Member>))
    }
}
impl<T: MapKey + MapCompare + 'static> EntrySet<T, T> {
    /// Tests all supplied elements or entries using the original live operations.
    pub fn contains_all(
        &self,
        entries: Option<&dyn Collection<Arc<dyn SameEntry<T>>>>,
    ) -> Result<bool> {
        self.owner.compare(T::equals_plan());
        let source = entries.map(|source| SameEntriesLoan { source });
        self.raw.contains_all_borrowed(
            source
                .as_ref()
                .map(|source| source as &dyn c::BorrowedEntries<Member>),
        )
    }
    /// Runs the original equality operation, including its nullable and failure behavior.
    pub fn equals(&self, other: Option<&dyn Set<Arc<dyn SameEntry<T>>>>) -> Result<bool> {
        // Original equalsSetHelper: identity, live sizes, containsAll, then
        // only actual NPE/CCE from that comparison become false.
        let Some(other)=other else{return Ok(false);};
        if self.set_identity() == other.set_identity() {
            return Ok(true);
        }
        let result = (|| Ok(self.size() == other.size()? && self.contains_all(Some(other))?))();
        match result {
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
}
impl<T: MapKey + 'static> EntrySet<T, T> {
    /// Runs this view’s original addAll operation and supported-operation checks.
    pub fn add_all(&self, entries: Option<&dyn Collection<Arc<dyn SameEntry<T>>>>) -> Result<bool> {
        let source = entries.map(|source| SameEntriesLoan { source });
        self.raw.add_all_borrowed(
            source
                .as_ref()
                .map(|source| source as &dyn c::BorrowedEntries<Member>),
        )
    }
}
struct EntryIterator<T> {
    iterator: Arc<MapIterator<T, T>>,
}
impl<T: MapKey + 'static> Cursor<Arc<dyn SameEntry<T>>> for EntryIterator<T> {
    fn has_next(&self) -> Result<bool> {
        Ok(self.iterator.has_next())
    }
    fn next(&self) -> Result<Option<Arc<dyn SameEntry<T>>>> {
        Ok(Some(self.iterator.next_entry()?))
    }
    fn remove(&self) -> Result<()> {
        self.iterator.remove()
    }
}
impl<T: MapKey + MapCompare + 'static> Collection<Arc<dyn SameEntry<T>>> for EntrySet<T, T> {
    fn size(&self) -> Result<i32> {
        Ok(self.size())
    }
    fn contains(&self, entry: Option<&Arc<dyn SameEntry<T>>>) -> Result<bool> {
        self.contains(entry.map(AsRef::as_ref))
    }
    fn iterator(&self) -> Result<Box<dyn Cursor<Arc<dyn SameEntry<T>>>>> {
        Ok(Box::new(EntryIterator {
            iterator: self.iterator(),
        }))
    }
    fn contains_all(
        &self,
        entries: Option<&dyn Collection<Arc<dyn SameEntry<T>>>>,
    ) -> Result<bool> {
        self.contains_all(entries)
    }
}
impl<T: MapKey + MapCompare + 'static> Set<Arc<dyn SameEntry<T>>> for EntrySet<T, T> {
    fn set_identity(&self) -> usize {
        Set::<Arc<dyn SameEntry<Member>>>::set_identity(&self.raw)
    }
}
impl<K: MapKey, V: MapHash> EntrySet<K, V> {
    /// Computes the original sum of actual entry or element hashes.
    pub fn hash_code(&self) -> Result<i32> {
        self.owner.hash(V::hash_plan());
        self.raw.hash_code::<Member>()
    }
}

/// Typed view of one original result array, without copying its members twice.
pub struct Array<T> {
    raw: c::ObjectArray<Member>,
    _type: PhantomData<(T, fn(T) -> T)>,
}
impl<T> Clone for Array<T> {
    fn clone(&self) -> Self {
        Self {
            raw: self.raw.clone(),
            _type: PhantomData,
        }
    }
}
impl<T: MapData> Array<T> {
    /// Returns the actual nullable member at the requested key or array index.
    pub fn get(&self, index: i32) -> Result<Option<T>> {
        value(self.raw.get(index)?)
    }
    /// Tests whether both facades retain the same actual result array.
    pub fn same_array(&self, other: &Self) -> bool {
        self.raw.same_array(&other.raw)
    }
}
impl<T: MapData> TypedArray<T> for Array<T> {
    fn len(&self) -> i32 {
        self.raw.len()
    }
    fn new_same_component(&self, length: i32) -> Result<Self> {
        Ok(Self {
            raw: self.raw.new_same_component(length)?,
            _type: PhantomData,
        })
    }
    fn store(&self, index: i32, item: Option<T>) -> Result<()> {
        self.raw.store(index, member(item.as_ref(), Role::Key)?)
    }
}
// Cloning A retains the same array. Allocation, if needed, is performed once
// by the original target's new_same_component, not by a temporary member copy.
struct ArrayLoan<T, A> {
    array: A,
    _type: PhantomData<fn(T) -> T>,
}
impl<T, A: Clone> Clone for ArrayLoan<T, A> {
    fn clone(&self) -> Self {
        Self {
            array: self.array.clone(),
            _type: PhantomData,
        }
    }
}
impl<T: MapData, A: TypedArray<T>> TypedArray<Member> for ArrayLoan<T, A> {
    fn len(&self) -> i32 {
        self.array.len()
    }
    fn new_same_component(&self, length: i32) -> Result<Self> {
        Ok(Self {
            array: self.array.new_same_component(length)?,
            _type: PhantomData,
        })
    }
    fn store(&self, index: i32, item: Option<Member>) -> Result<()> {
        self.array.store(index, value(item)?)
    }
}
