// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FastSafeIterableMap: the same SafeIterableMap plus a real shared
//! Core HashMap<K,Entry>. No Rust/APP hash table duplicates Core's algorithm.
use crate::{Entry,Iter,SafeIterableMap};
use native_application_abi::{DeclaredReferenceClass, Reference};
use native_handler_runtime::CallbackFailure;
use native_hash_map_sdk::{ObjectKey, ResidentHashMap};
use std::{any::TypeId, ffi::c_void, sync::{Arc, Mutex}};

static INDEX_ENTRY_CLASS: DeclaredReferenceClass = DeclaredReferenceClass::new();
pub struct FastSafeIterableMap<T:Send+Sync+'static>{
    linked:Mutex<SafeIterableMap<T>>,index:ResidentHashMap,
}
// API: M:java.util.Map#put(K,V)
unsafe extern "C" fn retain<T:Send+Sync+'static>(data:*const c_void){Arc::increment_strong_count(data.cast::<Entry<T>>());}
// API: M:java.util.Map#put(K,V)
unsafe extern "C" fn release<T:Send+Sync+'static>(data:*const c_void){drop(Arc::from_raw(data.cast::<Entry<T>>()));}
impl<T:Send+Sync+'static> FastSafeIterableMap<T>{
    pub fn new()->Result<Self,CallbackFailure>{
        let linked=Mutex::new(SafeIterableMap::new());
        Ok(Self{linked,index:ResidentHashMap::new()?})
    }
    pub fn get(&self,key:&ObjectKey)->Result<Option<Arc<Entry<T>>>,CallbackFailure>{
        self.index.get_object(Some(key))?.map(|loan|unsafe{
            let object=loan.as_reference();
            // Only this index issues the class. All of its repr(C) entries
            // start with the type ID, irrespective of the payload layout.
            if !object.has_class(INDEX_ENTRY_CLASS.identity())
                || *object.as_ptr().cast::<TypeId>() != TypeId::of::<T>() {
                return Err(native_throwable_sdk::class_cast_message(None));
            }
            Arc::increment_strong_count(object.as_ptr().cast::<Entry<T>>());
            Ok(Arc::from_raw(object.as_ptr().cast::<Entry<T>>()))
        }).transpose()
    }
    pub fn contains(&self,key:&ObjectKey)->Result<bool,CallbackFailure>{Ok(self.get(key)?.is_some())}
    pub fn previous(&self,key:&ObjectKey)->Result<Option<Arc<Entry<T>>>,CallbackFailure>{
        // Original ceil performs containsKey THEN another HashMap.get.
        if !self.contains(key)?{return Ok(None);}
        let entry=self.get(key)?.expect("serialized original key remains present");
        Ok(self.linked.lock().unwrap().previous_entry(&entry))
    }
    /// Linked put precedes HashMap.put. An index allocation failure leaves the
    /// original linked-entry prefix intact, exactly as the Java expression.
    ///
    /// # Safety
    /// The retained key and its operations support worker-thread retirement.
    pub unsafe fn put_if_absent(&self,key:&ObjectKey,value:T)->Result<(Arc<Entry<T>>,bool),CallbackFailure>{
        if let Some(old)=self.get(key)?{return Ok((old,false));}
        let entry=self.linked.lock().unwrap().put(key.object.as_ptr() as usize,value);
        let reference = unsafe { Reference::from_class_parts(Arc::into_raw(entry.clone()).cast(),
            retain::<T>, release::<T>, INDEX_ENTRY_CLASS.identity()) };
        drop(unsafe { self.index.put_object(Some(key), Some(&reference)) }?);
        Ok((entry,true))
    }
    pub fn remove(&self,key:&ObjectKey)->Result<Option<Arc<Entry<T>>>,CallbackFailure>{
        let old=self.get(key)?;
        let removed=if let Some(old)=old.as_ref(){Some(self.linked.lock().unwrap().remove_entry(old))}else{None};
        // Original remove calls mHashMap.remove even when super.remove misses.
        drop(self.index.remove_object(Some(key))?);drop(old);Ok(removed)
    }
    pub fn len(&self)->usize{self.linked.lock().unwrap().len()}
    pub fn eldest(&self)->Option<Arc<Entry<T>>>{self.linked.lock().unwrap().eldest()}
    pub fn newest(&self)->Option<Arc<Entry<T>>>{self.linked.lock().unwrap().newest()}
    pub fn entries(&self)->Vec<Arc<Entry<T>>>{self.linked.lock().unwrap().entries()}
    pub fn iterator_with_additions(&self)->Iter<T>{self.linked.lock().unwrap().iterator_with_additions()}
    pub fn descending_iterator(&self)->Iter<T>{self.linked.lock().unwrap().descending_iterator()}
    pub fn next(&self,iter:&Iter<T>)->(Option<Arc<Entry<T>>>,Option<Arc<Entry<T>>>){self.linked.lock().unwrap().next(iter)}
}
