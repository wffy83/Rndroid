// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Core HashMap, including the selected EventInstancesMap String-key projection.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{borrow::Borrow, cmp::Ordering, ffi::c_void, sync::{Arc, Mutex, atomic::{AtomicU32,Ordering as AtomicOrdering}}};
/// Same original object-key specialization, declared from its existing canonical source.
#[path="object_api.rs"]
pub mod object_api;
// Java HashMap's default construction still does not hash or compare a key. The
// earlier vacant-bucket remove projection retains its explicit occupied-key limit;
// the independent selected String-key API below uses the same actual Core algorithm.
// String keys are immutable original UTF-16 values. This selected private APP
// subclass has no mixed-class/null-key producer; hashing, equality and tree-bin
// comparison still execute in this original Core HashMap implementation.
#[derive(Clone, Eq, PartialEq)]
struct StringKey(Arc<Vec<u16>>);
impl Borrow<[u16]> for StringKey { fn borrow(&self) -> &[u16] { &self.0 } }
impl super::Key for [u16] {
    fn class_hash(&self) -> i32 {
        self.iter().fold(0i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(*unit)))
    }
    fn compare(&self, other: &Self) -> Ordering { self.cmp(other) }
    fn comparable_order(&self,other:&Self)->Option<Ordering>{Some(self.compare(other))}
}
impl super::Key for StringKey {
    fn class_hash(&self) -> i32 { super::Key::class_hash(self.0.as_slice()) }
    fn compare(&self, other: &Self) -> Ordering { self.0.cmp(&other.0) }
    fn comparable_order(&self,other:&Self)->Option<Ordering>{Some(self.compare(other))}
}
// Arc clones only a resident header under the map loan; foreign reference
// retain/release and output callbacks always run after that loan ends.
enum Storage {
    Empty,
    Strings(super::TableMap<StringKey, Option<Arc<Reference>>>),
    Declared(object_api::Map),
}
// One original table per constructor. These are monomorphizations for the
// actual key families, not independent String/Object maps on the same object.
struct Object { map: Mutex<Storage>, mod_count:AtomicU32 }
// API: C:java.util.HashMap#<init>()
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<Object>()); }
// API: C:java.util.HashMap#<init>()
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<Object>())); }
/// Original default constructor, allocating its first table only on a later mutation.
/// # Safety
/// Output is aligned writable storage for one Core-owned API object reference.
// API: C:java.util.HashMap#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_hash_map_sdk_new(output: *mut Reference) -> *mut c_void {
    let value = Arc::new(Object { map: Mutex::new(Storage::Empty),mod_count:AtomicU32::new(0) });
    output.write(unsafe { Reference::from_class_parts(Arc::into_raw(value).cast(), retain, release, REFERENCE_CLASS.identity()) });
    std::ptr::null_mut()
}

/// Original remove's reached null-table/vacant-bucket branch, after the actual
/// class hashCode. Positive Animator production and key comparisons are not
/// implemented by this constructor-only facet and cannot return false success.
/// # Safety
/// reference is this live Core constructor object; key/class_hash correspond to
/// its same actual API object. The synchronous receiver does not unwind.
// API: M:java.util.Map#remove(Object)
#[no_mangle]
pub unsafe extern "C" fn native_hash_map_sdk_remove(reference: *const Reference,
    key: *const Reference, class_hash: i32, context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const Reference)) -> *mut c_void {
    let result = (|| {
        let reference = reference.as_ref().ok_or_else(|| boundary("HashMap receiver is absent"))?;
        if !reference.has_class(REFERENCE_CLASS.identity()) {
            return Err(boundary("HashMap has another actual constructor issuer"));
        }
        let hash = super::spread_hash(if key.is_null() { 0 } else { class_hash });
        let map = &*reference.as_ptr().cast::<Object>();
        let present = match &*map.map.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
            Storage::Empty => false,
            Storage::Strings(map) => map.remove_bucket_present(hash),
            Storage::Declared(map) => map.remove_bucket_present(hash),
        };
        if present { return Err(boundary("HashMap.remove occupied-key/Animator production is not paired")); }
        receive(context, std::ptr::null());
        Ok(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}

unsafe fn object<'a>(reference: *const Reference) -> Result<&'a Object, CallbackFailure> {
    let reference = reference.as_ref().ok_or_else(|| boundary("HashMap receiver is absent"))?;
    if !reference.has_class(REFERENCE_CLASS.identity()) {
        return Err(boundary("HashMap has another actual constructor issuer"));
    }
    Ok(&*reference.as_ptr().cast::<Object>())
}
unsafe fn units<'a>(key: *const u16, length: usize) -> &'a [u16] {
    if length == 0 { &[] } else { std::slice::from_raw_parts(key, length) }
}
fn result(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

use crate::native_integer_hash_map::inherited::{Owner,Scope,TreeFailure};
struct Strings<'a>(&'a Object);
type StringMap=super::TableMap<StringKey,Option<Arc<Reference>>>;
impl<'a> Strings<'a>{
    fn new(object:&'a Object)->Result<Self,CallbackFailure>{
        let wrong={let storage=object.map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);matches!(&*storage,Storage::Declared(_))};
        if wrong{Err(boundary("mixed String/declared HashMap keys are not selected"))}else{Ok(Self(object))}
    }
    fn ensure(&self){let mut storage=self.0.map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if matches!(&*storage,Storage::Empty){*storage=Storage::Strings(super::TableMap::new());}
    }
}
unsafe impl Owner for Strings<'_>{
    type Key=StringKey;type Value=Option<Arc<Reference>>;type Input=Option<Arc<Reference>>;type Output=Option<Arc<Reference>>;
    fn read<R>(&self,f:impl FnOnce(Option<&StringMap>)->R)->R{
        let storage=self.0.map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        f(match &*storage{Storage::Strings(map)=>Some(map),_=>None})
    }
    fn write<R>(&self,f:impl FnOnce(Option<&mut StringMap>)->R)->R{
        let mut storage=self.0.map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        f(match &mut*storage{Storage::Strings(map)=>Some(map),_=>None})
    }
    fn changed(&self){self.0.mod_count.fetch_add(1,AtomicOrdering::Relaxed);}
    fn new_value(&self,_:&StringKey,value:&Self::Input,_:bool)->Result<Self::Value,CallbackFailure>{Ok(value.clone())}
    fn replacement_value(&self,_:&StringKey,value:&Self::Value,_:bool)->Result<Self::Value,CallbackFailure>{Ok(value.clone())}
    fn replace(&self,index:usize,value:&Self::Input)->Self::Output{
        self.write(|map|std::mem::replace(&mut map.expect("String original map").entries[index].value,value.clone()))
    }
    fn value(&self,value:&Self::Value)->Self::Output{value.clone()}
    fn accessed(&self,_:&Self::Value){}
    fn removed(&self,_:&Self::Value){}
    fn inserted(&self,_:bool)->Result<(),CallbackFailure>{Ok(())}
    fn tree_failure(&self,error:TreeFailure)->CallbackFailure{crate::native_integer_hash_map::map::tree_failure(error)}
}
fn copied_key(key:&[u16])->Result<StringKey,CallbackFailure>{
    let mut copied=Vec::new();copied.try_reserve_exact(key.len()).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
    copied.extend_from_slice(key);Ok(StringKey(Arc::new(copied)))
}
/// Same HashMap.put for the actual EventInstancesMap String-key family. Replacing
/// a value preserves the stored key/table position and returns the old nullable value.
/// # Safety
/// Receiver is live, key borrows length units and value is a live original object
/// reference when present. The synchronous receiver retains an escaping result.
// API: M:java.util.Map#put(K,V)
#[no_mangle]
pub unsafe extern "C" fn native_hash_map_sdk_put_string(reference: *const Reference,
    key: *const u16, length: usize, value: *const Reference, context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const Reference)) -> *mut c_void {
    result((|| {
        let object = object(reference)?;
        let key=copied_key(units(key,length))?;
        let value=value.as_ref().map(|value|Arc::new(value.clone()));
        let owner=Strings::new(object)?;owner.ensure();
        let query=crate::native_integer_hash_map::map::Borrowed{key:&key,stored:Some(&key),hash:super::spread_hash(super::Key::class_hash(&key))};
        let previous=Scope::new(&owner).put(&query,&value,true)?.flatten();
        receive(context,previous.as_deref().map_or(std::ptr::null(),|value|value));
        Ok(())
    })())
}

/// Same HashMap.get; nullable/missing values both return null. The table and
/// all collision/tree-bin rules are the existing original owner implementation.
/// # Safety
/// Receiver/key remain live. A storing synchronous receiver retains the result.
// API: M:java.util.Map#get(Object)
#[no_mangle]
pub unsafe extern "C" fn native_hash_map_sdk_get_string(reference: *const Reference,
    key: *const u16, length: usize, context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const Reference)) -> *mut c_void {
    result((|| {
        let object = object(reference)?;
        let owner=Strings::new(object)?;let key=units(key,length);
        let query=crate::native_integer_hash_map::map::Borrowed::<StringKey,[u16]>{key,stored:None,hash:super::spread_hash(super::Key::class_hash(key))};
        let selected=Scope::new(&owner).get(&query,|value|value.flatten())?;
        receive(context, selected.as_deref().map_or(std::ptr::null(), |value| value));
        Ok(())
    })())
}

/// Same HashMap.computeIfAbsent for immutable String keys, including its
/// pre-resize, head insertion and modification check around the mapping.
/// # Safety
/// Original serialized map, borrowed key, synchronous non-unwinding callbacks.
// API: M:java.util.Map#computeIfAbsent(K,java.util.function.Function<?superK,?extendsV>)
#[no_mangle]
pub unsafe extern "C" fn native_hash_map_sdk_compute_if_absent_string(reference:*const Reference,
    key:*const u16,length:usize,mapping_context:*mut c_void,
    mapping:unsafe extern "C" fn(*mut c_void,*mut bool,*mut Reference)->*mut c_void,
    context:*mut c_void,receive:unsafe extern "C" fn(*mut c_void,*const Reference))->*mut c_void{
    result((||{
        let object=object(reference)?;let key=copied_key(units(key,length))?;
        let owner=Strings::new(object)?;owner.ensure();let mut scope=Scope::new(&owner);scope.prepare(true)?;
        let query=crate::native_integer_hash_map::map::Borrowed{key:&key,stored:Some(&key),hash:super::spread_hash(super::Key::class_hash(&key))};
        let(first,tree,found,count)=scope.computed_lookup(&query)?;
        let old=found.and_then(|index|scope.with_read(|map|map.entries[index].value.clone()));
        if old.is_some(){receive(context,old.as_deref().map_or(std::ptr::null(),|value|value));return Ok(());}
        let mc=object.mod_count.load(AtomicOrdering::Relaxed);
        let mut present=false;let mut output=std::mem::MaybeUninit::uninit();
        let failure=mapping(mapping_context,&mut present,output.as_mut_ptr());
        if !failure.is_null(){return Err(CallbackFailure::from_owned_handle(failure));}
        let value=if present{Some(output.assume_init())}else{None};
        if mc!=object.mod_count.load(AtomicOrdering::Relaxed){return Err(native_throwable_sdk::concurrent_modification_failure());}
        let Some(value)=value else{receive(context,std::ptr::null());return Ok(());};let value=Arc::new(value);
        let retired=if let Some(index)=found{
            scope.with_write(|map|std::mem::replace(&mut map.entries[index].value,Some(value.clone())))
        }else{
            scope.computed_insert(&query,&Some(value.clone()),first,tree,count)?;
            scope.with_write(|map|{object.mod_count.store(mc.wrapping_add(1),AtomicOrdering::Relaxed);
                map.mod_count=map.mod_count.wrapping_add(1);map.size=map.size.wrapping_add(1);});None
        };
        // Mapping may have replaced this same node without a structural change.
        // Its intervening old value retires only after the storage guard ends.
        drop(retired);receive(context,&*value);Ok(())
    })())
}

/// Same removeNode on the actual String-key table, returning the original value.
/// # Safety
/// Receiver/key remain live; the synchronous collector retains an escaping value.
// API: M:java.util.Map#remove(Object)
#[no_mangle]
pub unsafe extern "C" fn native_hash_map_sdk_remove_string(reference:*const Reference,
    key:*const u16,length:usize,context:*mut c_void,
    receive:unsafe extern "C" fn(*mut c_void,*const Reference))->*mut c_void{
    result((||{let object=object(reference)?;
        let owner=Strings::new(object)?;let key=units(key,length);
        let query=crate::native_integer_hash_map::map::Borrowed::<StringKey,[u16]>{key,stored:None,hash:super::spread_hash(super::Key::class_hash(key))};
        let removed=Scope::new(&owner).remove(&query)?;
        let value=removed.flatten();receive(context,value.as_deref().map_or(std::ptr::null(),|value|value));Ok(())})())
}

/// Original keySet iterator order for the reached non-escaping view. The APP
/// does not structurally modify this map after keySet; only its list values change.
/// Strings remain the same immutable stored keys through all result callbacks.
/// # Safety
/// Receiver is live, callback copies each key synchronously, never unwinds and
/// returns false only when its result allocation fails. No Java callback is invoked.
// API: M:java.util.Map#keySet()
#[no_mangle]
pub unsafe extern "C" fn native_hash_map_sdk_string_keys(reference: *const Reference,
    context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool) -> *mut c_void {
    result((|| {
        let object = object(reference)?;
        let keys = {
            let storage = object.map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let map = match &*storage {
                Storage::Empty => { return Ok(()); }
                Storage::Strings(map) => map,
                _ => return Err(boundary("mixed String/declared HashMap keys are not selected")),
            };
            let mut keys = Vec::new();
            keys.try_reserve_exact(map.len()).map(|()| {
                for bin in 0..map.bins.len(){let mut at=map.bins[bin].first;while let Some(index)=at{
                    let node=&map.entries[index];keys.push(node.key.0.clone());at=node.next;
                }}
                keys
            })
        }.map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        for key in keys {
            if !receive(context, key.as_ptr(), key.len()) {
                return Err(native_throwable_sdk::out_of_memory_failure());
            }
        }
        Ok(())
    })())
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
