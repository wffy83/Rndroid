// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original HashSet<String/null> allocation; no Framework or APP table copy.
use crate::native_integer_hash_map::{HashMap, Key};
use std::{cmp::Ordering, collections::TryReserveError, sync::{Arc, Mutex, MutexGuard}};
#[derive(Clone, PartialEq, Eq)]
struct StringKey(Option<Vec<u16>>);
impl Key for StringKey {
    fn class_hash(&self)->i32{self.0.as_ref().map_or(0,|value|value.iter().fold(0i32,
        |hash,unit|hash.wrapping_mul(31).wrapping_add(i32::from(*unit))))}
    fn compare(&self,other:&Self)->Ordering{self.0.cmp(&other.0)}
    fn comparable_order(&self,other:&Self)->Option<Ordering>{if self.0.is_some()&&other.0.is_some(){Some(self.compare(other))}else{None}}
}
/// SAME original nullable-String HashSet, with one independent original HashMap.
/// map / member / original backing table / last Set or open read cursor release.
/// Its private HashMap values are always unit, with a nonvirtual data-only Clone.
pub struct StringSet { map: HashMap<StringKey,()> }
/// cursor / member / same original HashMap and next/current nodes / final iterator release.
pub struct StringIterator { cursor: Mutex<crate::native_integer_hash_map::cursor::KeyCursor<StringKey,()>> }
impl StringIterator {
    /// Original HashIterator.hasNext, without a modification-count check.
    pub fn has_next(&self)->bool{lock(&self.cursor).has_next()}
    /// Original nextNode advance/fail-fast, then the selected immutable String value loan.
    pub fn next(&self)->Result<Option<Vec<u16>>,native_handler_runtime::CallbackFailure>{
        use crate::native_integer_hash_map::cursor::CursorError;
        let value={lock(&self.cursor).next_with(|key|key.0.as_ref().map(|value|{
            let mut copy=Vec::new();copy.try_reserve_exact(value.len())?;
            copy.extend_from_slice(value);Ok::<_,TryReserveError>(copy)
        }).transpose())};
        value.map_err(|error|match error{
            CursorError::ConcurrentModification=>native_throwable_sdk::concurrent_modification_failure(),
            CursorError::NoSuchElement=>native_throwable_sdk::runtime_exception_declared_message("java.util.NoSuchElementException",None),
            CursorError::Copy(_)=>native_throwable_sdk::out_of_memory_failure(),
        })
    }
}
impl std::fmt::Debug for StringSet {
    fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        out.debug_struct("HashSet").field("size",&self.map.len()).finish()
    }
}
impl StringSet {
    /// Original HashSet() leaves its one original HashMap table unallocated.
    pub fn new()->Arc<Self>{Arc::new(Self{map:unsafe { HashMap::new() }})}
    /// Original HashSet.add delegates to its same backing map.put/PRESENT.
    pub fn add(&self,value:Option<Vec<u16>>)->Result<bool,native_handler_runtime::CallbackFailure>{
        self.map.put(StringKey(value),()).map(|previous|previous.is_none())
    }
    /// Original HashSet.contains delegates to this same backing map.get key.
    /// The argument is an original nullable String's UTF16 value carrier; no
    /// second set, scan, alternate hash or coerced null identity is used.
    pub fn contains(&self,value:Option<Vec<u16>>)->bool{
        self.map.get_key(&StringKey(value)).is_some()
    }
    /// Original size, not a count of a copied view.
    pub fn len(&self)->usize{self.map.len()}
    /// Original AbstractCollection.isEmpty reads this same backing map's size.
    pub fn is_empty(&self)->bool{self.map.is_empty()}
    /// AbstractCollection.containsAll iterates the supplied collection and
    /// tests this same set. Strings have no foreign equality/reentrant code.
    pub fn contains_all(&self,other:&Self)->Result<bool,crate::native_integer_hash_map::cursor::CursorError<std::convert::Infallible>>{
        if std::ptr::eq(self,other){return Ok(true);}
        let mut cursor=crate::native_integer_hash_map::cursor::KeyCursor::new(other.map.clone());
        while cursor.has_next(){let key=cursor.next_key_loan()?;
            if self.map.get_key(&*key).is_none(){return Ok(false);}
        }Ok(true)
    }
    /// XmlUtils.readThisSetXml uses HashSet(), then adds in parser order.
    pub fn from_xml_values(values:Vec<Option<Vec<u16>>>)->Result<Arc<Self>,native_handler_runtime::CallbackFailure>{
        Self::fill(unsafe { HashMap::new() },values)
    }
    /// HashSet(Collection) sizes the same backing map BEFORE opening the source iterator.
    pub fn for_collection_size(size:i32)->Arc<Self>{
        let capacity=((size as f32/0.75f32)as i32).wrapping_add(1).max(16)as usize;
        Arc::new(Self{map:unsafe { HashMap::with_capacity(capacity) }})
    }
    /// Original iterator retains the backing map, not a copied element array.
    pub fn iterator(&self)->Arc<StringIterator>{
        Arc::new(StringIterator{cursor:Mutex::new(crate::native_integer_hash_map::cursor::KeyCursor::new(self.map.clone()))})
    }
    fn fill(map:HashMap<StringKey,()>,values:Vec<Option<Vec<u16>>>)->Result<Arc<Self>,native_handler_runtime::CallbackFailure>{
        for value in values { map.put(StringKey(value),())?; }
        Ok(Arc::new(Self{map}))
    }
    /// Collection.toArray/read-side projection in this SAME backing table's
    /// actual bucket/linked-bin/tree order, including null. No foreign callback
    /// is made while its private storage is borrowed.
    pub fn copied_values(&self)->Vec<Option<Vec<u16>>>{
        self.map.keys_to_array(|key|key.0.clone()).unwrap_or_else(|_|
            std::alloc::handle_alloc_error(std::alloc::Layout::new::<Option<Vec<u16>>>()))
    }
    /// Original Set.equals identity, size and membership. Its primitive cursor
    /// failure is delivered to the caller BEFORE any Throwable is constructed,
    /// so an enclosing original monitor can shed its short data loans first.
    pub fn same_elements(&self,other:&Self)->Result<bool,crate::native_integer_hash_map::cursor::CursorError<std::convert::Infallible>>{
        if std::ptr::eq(self,other){return Ok(true);}
        if self.len()!=other.len(){return Ok(false);}
        self.contains_all(other)
    }

}
fn lock<T>(field:&Mutex<T>)->MutexGuard<'_,T>{field.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}
