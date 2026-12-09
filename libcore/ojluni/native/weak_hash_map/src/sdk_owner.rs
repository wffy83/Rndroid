// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! One CoreOj WeakHashMap specialization for the original MAIN identity-key
//! consumers. APPs do not instantiate/duplicate the WeakHashMap algorithm.
//! Real values removed by expunge/resize retire after the original mutable
//! borrow ends; APP shadow arrays are not needed to prevent reentrant Drop.
use crate::native_core_oj::native_weak_identity_hash_map::{IdentityMap,weak_api::{IdentityWeakKey,Value}};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{cell::RefCell,ffi::c_void,rc::Rc};
struct Entry{key:IdentityWeakKey,value:Value}
struct Map{values:RefCell<IdentityMap<Entry>>}
unsafe fn map(reference:*const Reference)->Result<Rc<Map>,CallbackFailure>{
    let reference=reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !reference.has_class(REFERENCE_CLASS.identity()){
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,"same original Core WeakHashMap object required")));}
    Rc::increment_strong_count(reference.as_ptr().cast::<Map>());Ok(Rc::from_raw(reference.as_ptr().cast::<Map>()))
}
fn live(entry:&Entry)->bool{unsafe{(entry.key.is_alive)(entry.key.weak.as_ptr())}}
// Reserve before changing the map, so retirement itself cannot allocate in
// the mutable operation. These are only actual removed entries, never live
// value mirrors or weak-key roots. OOM leaves the operation unstarted.
fn retirement(owner:&Map)->Result<Vec<Entry>,CallbackFailure>{
    let mut retired=Vec::new();
    retired.try_reserve_exact(owner.values.borrow().len().saturating_add(1))
        .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
    Ok(retired)
}
fn copy(value:&Value)->Value{Value{object:value.object.clone()}}
// API: C:java.util.WeakHashMap#<init>()
unsafe extern "C" fn retain(data:*const c_void){Rc::increment_strong_count(data.cast::<Map>());}
// API: C:java.util.WeakHashMap#<init>()
unsafe extern "C" fn release(data:*const c_void){drop(Rc::from_raw(data.cast::<Map>()));}
/// Original no-argument constructor: capacity16 and load factor.75.
// API: C:java.util.WeakHashMap#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_weak_hash_map_sdk_new(output:*mut Reference)->*mut c_void{
    let values=match IdentityMap::try_with_capacity(16){Ok(value)=>value,Err(_)=>return native_throwable_sdk::out_of_memory_failure().into_owned_handle()};
    let map=Rc::new(Map{values:RefCell::new(values)});
    output.write(unsafe { Reference::from_class_parts(Rc::into_raw(map).cast(),retain,release, REFERENCE_CLASS.identity()) });std::ptr::null_mut()
}
// API: M:java.util.AbstractMap#get(Object)
#[no_mangle]
pub unsafe extern "C" fn native_weak_hash_map_sdk_get(receiver:*const Reference,key:*const IdentityWeakKey,
    present:*mut bool,output:*mut Value)->*mut c_void{
    let result=(||{let owner=map(receiver)?;let key=key.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut retired=retirement(&owner)?;
        let result={let mut values=owner.values.borrow_mut();
            values.expunge_retiring(&live,&mut |value|retired.push(value));
            values.get(key.identity).map(|entry|copy(&entry.value))};
        drop(retired);
        present.write(result.is_some());if let Some(value)=result{output.write(value);}Ok::<_,CallbackFailure>(())})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
// API: M:java.util.AbstractMap#put(K,V)
#[no_mangle]
pub unsafe extern "C" fn native_weak_hash_map_sdk_put(receiver:*const Reference,key:*const IdentityWeakKey,value:*const Reference,
    stored:*mut bool,present:*mut bool,output:*mut Value)->*mut c_void{
    stored.write(false);
    let result=(||{let owner=map(receiver)?;let key=key.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        
        let mut retired=retirement(&owner)?;
        let incoming=Entry{key:key.clone(),value:Value{object:value.clone()}};
        let result=owner.values.borrow_mut().try_put_retiring(key.identity,incoming,&live,&mut |value|retired.push(value));
        drop(retired);
        let old=match result{Ok(old)=>{stored.write(true);old},
            Err(error)=>{stored.write(error.stored);return Err(native_throwable_sdk::out_of_memory_failure());}};
        present.write(old.is_some());if let Some(old)=old{output.write(old.value);}Ok::<_,CallbackFailure>(())})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
// API: M:java.util.AbstractMap#remove(Object)
#[no_mangle]
pub unsafe extern "C" fn native_weak_hash_map_sdk_remove(receiver:*const Reference,key:*const IdentityWeakKey,
    present:*mut bool,output:*mut Value)->*mut c_void{
    let result=(||{let owner=map(receiver)?;let key=key.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut retired=retirement(&owner)?;
        let old=owner.values.borrow_mut().remove_retiring(key.identity,&live,&mut |value|retired.push(value));
        drop(retired);
        present.write(old.is_some());if let Some(old)=old{output.write(old.value);}Ok::<_,CallbackFailure>(())})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
