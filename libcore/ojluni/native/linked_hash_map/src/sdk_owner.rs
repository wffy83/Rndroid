// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SDK of the same Core LinkedHashMap. Constructor and all cold reads retain
//! the original object; no APP algorithm or second cache is instantiated.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::Arc};
// API: C:java.util.LinkedHashMap#<init>(), C:java.util.LinkedHashMap#<init>(int,float,boolean)
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<crate::native_linked_hash_map::LinkedHashMap>());}
// API: C:java.util.LinkedHashMap#<init>(), C:java.util.LinkedHashMap#<init>(int,float,boolean)
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<crate::native_linked_hash_map::LinkedHashMap>()));}
fn reference(value:crate::native_linked_hash_map::LinkedHashMap)->Reference{unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(value)).cast(),retain,release, REFERENCE_CLASS.identity()) }}
/// # Safety
/// Writable result; this original constructor has no occupied node or callback.
// API: C:java.util.LinkedHashMap#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_linked_hash_map_sdk_new(output:*mut Reference){output.write(reference(crate::native_linked_hash_map::LinkedHashMap::new()));}
/// # Safety
/// Writable result for the actual (0,.75,true) superclass constructor.
// API: C:java.util.LinkedHashMap#<init>(int,float,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_linked_hash_map_sdk_new_access_order(output:*mut Reference)->*mut c_void{
    output.write(reference(crate::native_linked_hash_map::LinkedHashMap::new_integer_access_order()));std::ptr::null_mut()
}
/// # Safety
/// Exclusive writable result for the original integer-key capacity constructor.
// API: C:java.util.LinkedHashMap#<init>(int)
#[no_mangle]
pub unsafe extern "C" fn native_linked_hash_map_sdk_new_integer_capacity(capacity:i32,output:*mut Reference)->*mut c_void{
    result((||{
        if capacity<0{return Err(native_throwable_sdk::illegal_argument_message(Some(
            &format!("Illegal initial capacity: {capacity}").to_utf16_vec())));}
        output.write(reference(crate::native_linked_hash_map::LinkedHashMap::new_integer_capacity(capacity as usize)));Ok(())
    })())
}
unsafe fn identity_key(key:*const Reference,id:u64,hash:i32)->Result<crate::native_linked_hash_map::IdentityKey,CallbackFailure>{
    Ok(crate::native_linked_hash_map::IdentityKey{object:key.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.clone(),
        identity:id,hash})
}
/// # Safety
/// Same constructor-issued default-Object key identity/hash and independent code.
// API: M:java.util.Map#containsKey(Object)
#[no_mangle]
pub unsafe extern "C" fn native_linked_hash_map_sdk_contains_identity(value:*const Reference,
    key:*const Reference,id:u64,hash:i32,out:*mut bool)->*mut c_void{
    result((||{out.write(object(value)?.contains_identity(&identity_key(key,id,hash)?)?);Ok(())})())
}
/// # Safety
/// Same default-Object key and nullable value; collector borrows actual result/code.
// API: M:java.util.Map#put(K,V)
#[no_mangle]
pub unsafe extern "C" fn native_linked_hash_map_sdk_put_identity(value:*const Reference,
    key:*const Reference,id:u64,hash:i32,input:*const Reference,
    data:*mut c_void,receive:unsafe extern "C" fn(*mut c_void,*const Reference))->*mut c_void{
    result((||{let key=identity_key(key,id,hash)?;
        let old=object(value)?.put_identity(&key,input.as_ref())?;
        receive(data,old.as_ref().map_or(std::ptr::null(),|v|&v.object));Ok(())})())
}
/// # Safety
/// Actual equal key is retained by input through stored-key retirement and RETURN.
// API: M:java.util.Map#remove(Object)
#[no_mangle]
pub unsafe extern "C" fn native_linked_hash_map_sdk_remove_identity(value:*const Reference,
    key:*const Reference,id:u64,hash:i32,
    data:*mut c_void,receive:unsafe extern "C" fn(*mut c_void,*const Reference))->*mut c_void{
    result((||{let key=identity_key(key,id,hash)?;let old=object(value)?.remove_identity(&key)?;
        receive(data,old.as_ref().map_or(std::ptr::null(),|v|&v.object));Ok(())})())
}
unsafe fn object<'a>(value:*const Reference)->Result<&'a crate::native_linked_hash_map::LinkedHashMap,CallbackFailure>{
    let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(REFERENCE_CLASS.identity()){
        return Err(super::boundary("LinkedHashMap receiver has another original issuer"));}
    Ok(&*value.as_ptr().cast::<crate::native_linked_hash_map::LinkedHashMap>())
}
fn result(result:Result<(),CallbackFailure>)->*mut c_void{result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)}
/// # Safety
/// Original live receiver and writable primitive output.
// API: M:java.util.Map#size()
#[no_mangle]
pub unsafe extern "C" fn native_linked_hash_map_sdk_size(value:*const Reference,out:*mut i32)->*mut c_void{
    result((||{out.write(object(value)?.size());Ok(())})())
}
/// # Safety
/// The caller has evaluated original Integer.valueOf/hashCode before this call;
/// receiver and synchronous nullable output collector are live/non-unwinding.
// API: M:java.util.Map#get(Object), M:java.util.Map#remove(Object)
#[no_mangle]
pub unsafe extern "C" fn native_linked_hash_map_sdk_integer(value:*const Reference,key:i32,remove:bool,
    data:*mut c_void,receive:unsafe extern "C" fn(*mut c_void,*const Reference))->*mut c_void{
    result((||{let object=object(value)?;let selected=if remove{object.remove_integer(key)?}else{object.get_integer(key)?};
        receive(data,selected.as_ref().map_or(std::ptr::null(),|value|value));Ok(())})())
}
/// # Safety
/// Same live map and nullable value, with synchronous original return-value collector.
// API: M:java.util.Map#put(K,V)
#[no_mangle]
pub unsafe extern "C" fn native_linked_hash_map_sdk_put_integer(value: *const Reference, key: i32,
    input: *const Reference, data: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const Reference)) -> *mut c_void {
    result((|| {
        let old = object(value)?.put_integer(key, input.as_ref())?;
        receive(data, old.as_ref().map_or(std::ptr::null(), |entry| entry));
        Ok(())
    })())
}
/// # Safety
/// Original map and two exclusive writable scalar slots for this iteration.
// API: M:java.util.Map#entrySet()
#[no_mangle]
pub unsafe extern "C" fn native_linked_hash_map_sdk_first_integer_key(value: *const Reference,
    present: *mut bool, key: *mut i32) -> *mut c_void {
    result((|| {
        let first = object(value)?.first_integer_key()?;
        present.write(first.is_some());
        if let Some(first) = first { key.write(first); }
        Ok(())
    })())
}
/// # Safety
/// Original receiver; final releases never execute under the short table loan.
// API: M:java.util.Map#clear()
#[no_mangle]
pub unsafe extern "C" fn native_linked_hash_map_sdk_clear(value:*const Reference)->*mut c_void{result(object(value).and_then(crate::native_linked_hash_map::LinkedHashMap::clear))}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
