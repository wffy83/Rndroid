// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original HashSet<ComponentName/null>, backed by the SAME Core HashMap
//! specialization as other real Comparable ComponentName consumers.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_integer_hash_map::component_keys::{ComponentMap,ComponentInput};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::Arc};
struct ComponentSet{map:ComponentMap}
/// Synchronous immutable facts of the SAME original ComponentName allocation.
#[repr(C)]
pub struct Key{
    /// Original canonical ComponentName, never an APP tuple/object substitute.
    pub object:*const Reference,
    /// Actual package String value loan.
    pub package:*const u16,
    /// Package length.
    pub package_length:usize,
    /// Actual class String value loan.
    pub class:*const u16,
    /// Class length.
    pub class_length:usize,
    /// Actual ComponentName.hashCode result.
    pub hash:i32,
}
// API: C:java.util.HashSet#<init>()
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<ComponentSet>());}
// API: C:java.util.HashSet#<init>()
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<ComponentSet>()));}
unsafe fn receiver<'a>(value:*const Reference)->Result<&'a ComponentSet,CallbackFailure>{
    let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(REFERENCE_CLASS.identity()){
        return Err(native_throwable_sdk::illegal_argument_message(Some(&"same Core ComponentName HashSet required".to_utf16_vec())));}
    Ok(&*value.as_ptr().cast::<ComponentSet>())
}
unsafe fn input(key:*const Key)->Result<ComponentInput,CallbackFailure>{
    let Some(key)=key.as_ref()else{return Ok(ComponentMap::null_key());};
    let object=key.object.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    
    let package=if key.package_length==0{&[]}else{std::slice::from_raw_parts(key.package,key.package_length)};
    let class=if key.class_length==0{&[]}else{std::slice::from_raw_parts(key.class,key.class_length)};
    ComponentMap::key(object,package,class,key.hash)
}
/// Same HashSet constructor and class's single PRESENT, then new HashMap.
/// # Safety
/// Writable output. This actual key/value family is truly resident Send+Sync.
// API: C:java.util.HashSet#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_hash_set_component_new(out:*mut Reference)->*mut c_void{
    let present=super::main_object::present_reference();
    let set=Arc::new(ComponentSet{map:ComponentMap::new()});
    out.write(unsafe { Reference::from_class_parts(Arc::into_raw(set).cast(),retain,release, REFERENCE_CLASS.identity()) });drop(present);std::ptr::null_mut()
}
/// Same original add delegates key/null -> PRESENT to the original map.put.
/// # Safety
/// Canonical immutable ComponentName facts/code match the retained object and
/// stay live through failed growth, duplicate release and final foreign RETURN.
// API: M:java.util.Collection#add(E)
#[no_mangle]
pub unsafe extern "C" fn native_hash_set_component_add(value:*const Reference,key:*const Key,out:*mut bool)->*mut c_void{
    finish((||{let set=receiver(value)?;let key=input(key)?;let present=super::main_object::present_reference();
        out.write(set.map.put(&key,&present)?.is_none());Ok(())})())
}
/// Same original contains delegates this canonical query key to map.get.
/// # Safety
/// Same live original set/key facts and writable result; no APP map algorithm.
// API: M:java.util.Collection#contains(Object)
#[no_mangle]
pub unsafe extern "C" fn native_hash_set_component_contains(value:*const Reference,key:*const Key,out:*mut bool)->*mut c_void{
    finish((||{let set=receiver(value)?;let key=input(key)?;out.write(set.map.contains_key(&key));Ok(())})())
}
fn finish(value:Result<(),CallbackFailure>)->*mut c_void{value.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
