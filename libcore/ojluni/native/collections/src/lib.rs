// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Collections.SetFromMap for RV's pooling-container adapter set.
//! Both m and s refer to the SAME original passed IdentityHashMap state.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub mod pure_sort;
mod empty_list;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_boolean;
use crate::native_identity_hash_map::{sdk_owner, IdentityHashMap, Key, KeySet};
use std::{ffi::c_void, rc::Rc};
// The same original Collections.EMPTY_MAP process singleton. No element state,
// VM box, caller-local map or independent empty table is introduced.
struct EmptyMap(u8);
static EMPTY_MAP:EmptyMap=EmptyMap(0);
// API: M:java.util.Collections#emptyMap()
unsafe extern "C" fn retain_empty(_: *const c_void){}
// API: M:java.util.Collections#emptyMap()
unsafe extern "C" fn release_empty(_: *const c_void){}
/// # Safety
/// Writable original Map API reference result. The Core singleton is immortal.
// API: M:java.util.Collections#emptyMap()
#[no_mangle]
pub unsafe extern "C" fn native_collections_sdk_empty_map(output:*mut Reference){
    output.write(unsafe { Reference::from_class_parts((&EMPTY_MAP as *const EmptyMap).cast(),retain_empty,release_empty, EMPTY_REFERENCE_CLASS.identity()) });
}
/// # Safety
/// Same Core EMPTY_MAP and original evaluated key. The original method never
/// hashes, dereferences or compares that key, and returns its actual default.
// API: M:java.util.Map#getOrDefault(Object,V)
#[no_mangle]
pub unsafe extern "C" fn native_collections_sdk_empty_map_get_int(value:*const Reference,
    _key:*const Reference,default:i32,output:*mut i32)->*mut c_void{
    finish((||{let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if value.as_ptr()!=(&EMPTY_MAP as *const EmptyMap).cast()||!value.has_class(EMPTY_REFERENCE_CLASS.identity()){return Err(native_throwable_sdk::class_cast_message(None));}
        output.write(default);Ok(())})())
}
struct SetFromMap { map: Rc<IdentityHashMap>, _key_set: Rc<KeySet> }
// API: M:java.util.Collections#newSetFromMap(java.util.Map<E,java.lang.Boolean>)
unsafe extern "C" fn retain(data: *const c_void) { Rc::increment_strong_count(data.cast::<SetFromMap>()); }
// API: M:java.util.Collections#newSetFromMap(java.util.Map<E,java.lang.Boolean>)
unsafe extern "C" fn release(data: *const c_void) { drop(Rc::from_raw(data.cast::<SetFromMap>())); }
unsafe fn receiver<'a>(value: *const Reference) -> Result<&'a SetFromMap, CallbackFailure> {
    let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(REFERENCE_CLASS.identity()) {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData, "same Core SetFromMap required")));
    }
    Ok(&*value.as_ptr().cast::<SetFromMap>())
}
fn finish(result: Result<(), CallbackFailure>) -> *mut c_void { result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle) }
/// # Safety
/// Original MAIN map retained by its actual SDK wrapper through this call.
// API: M:java.util.Collections#newSetFromMap(java.util.Map<E,java.lang.Boolean>)
#[no_mangle]
pub unsafe extern "C" fn native_collections_sdk_new_set_from_map(map: *const Reference, output: *mut Reference) -> *mut c_void {
    finish((|| { let map = sdk_owner::acquire(map.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        if map.size() != 0 { return Err(native_throwable_sdk::illegal_argument_message(Some(&"Map is non-empty".to_utf16_vec()))); }
        let key_set = IdentityHashMap::key_set(&map);
        output.write(unsafe { Reference::from_class_parts(Rc::into_raw(Rc::new(SetFromMap { map, _key_set: key_set })).cast(), retain, release, REFERENCE_CLASS.identity()) }); Ok(()) })())
}
/// # Safety
/// Actual MAIN key Reference/hash/code, retained through original Map store.
// API: M:java.util.Collection#add(E)
#[no_mangle]
pub unsafe extern "C" fn native_collections_sdk_set_add_v2(value: *const Reference, object: *const Reference, identity_hash: i32,
    source: *const Reference,
     output: *mut bool) -> *mut c_void {
    finish((|| { let value = receiver(value)?;
        let key = Key { object: object.as_ref().cloned(), identity_hash, source: source.as_ref().cloned() };
        let old = value.map.put(key, Some(native_boolean::value_of(true)))?;
        output.write(old.is_none()); drop(old); Ok(()) })())
}
/// # Safety
/// Actual MAIN object/input/source survive every removed key release RETURN.
// API: M:java.util.Collection#remove(Object)
#[no_mangle]
pub unsafe extern "C" fn native_collections_sdk_set_remove(value: *const Reference, object: *const Reference, identity_hash: i32,
     output: *mut bool) -> *mut c_void {
    finish((|| { let value = receiver(value)?; let key = Key { object: object.as_ref().cloned(), identity_hash, source: None };
        let old = value.map.remove(&key); output.write(old.is_some()); drop(old); Ok(()) })())
}
/// # Safety
/// Same original MAIN SetFromMap receiver and primitive output.
// API: M:java.util.Collection#size()
#[no_mangle]
pub unsafe extern "C" fn native_collections_sdk_set_size(value: *const Reference, output: *mut i32) -> *mut c_void {
    finish((|| { output.write(receiver(value)?.map.size()); Ok(()) })())
}
/// # Safety
/// Same retained original MAIN key, used to prepare only its actual pending
/// field source removal. This neither invokes equals nor mutates the Map.
// API: M:java.util.Collection#contains(Object)
#[no_mangle]
pub unsafe extern "C" fn native_collections_sdk_set_contains(value: *const Reference, object: *const Reference, identity_hash: i32,
     output: *mut bool) -> *mut c_void {
    finish((|| { let value = receiver(value)?; let key = Key { object: object.as_ref().cloned(), identity_hash, source: None };
        output.write(value.map.contains_key(&key)); Ok(()) })())
}

/// Original Collections.reverse for the actual random-access ArrayList.
/// get/set move the SAME stored references; no APP list/algorithm is involved.
pub fn reverse_array_list(list:&crate::native_array_list::ArrayList)->Result<(),CallbackFailure>{
    let size=list.size();let mut forward=0;let mut backward=size.wrapping_sub(1);
    while forward<size/2{let left=list.get(forward)?;let right=list.set(backward,left)?;
        let old=list.set(forward,right)?;drop(old);forward+=1;backward-=1;}Ok(())
}
/// # Safety
/// Same original Core resident ArrayList, with its actual field/root retained.
// API: M:java.util.Collections#reverse(java.util.List<?>)
#[no_mangle]
pub unsafe extern "C" fn native_collections_sdk_reverse_array_list(list:*const Reference)->*mut c_void{
    finish((||{let reference=list.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let original=crate::native_array_list::acquire_resident_reference(reference)?;reverse_array_list(&original)})())
}
mod unmodifiable_list;
mod sort_list;

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static EMPTY_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
