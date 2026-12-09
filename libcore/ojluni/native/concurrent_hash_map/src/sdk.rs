// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless selected ConcurrentHashMap API, with the original map in CoreOj.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
pub use native_hash_map_sdk::ObjectKey;
#[derive(Clone)]
/// Same original Core concurrent map, with the selected immutable-key/Boolean family.
pub struct ConcurrentHashMap(Reference);
impl ConcurrentHashMap{
    /// Original empty constructor, retaining the null table until its first mutation.
    pub fn new()->Result<Self,CallbackFailure>{let mut out=MaybeUninit::uninit();
        checked(unsafe{native_concurrent_hash_map_sdk_new(out.as_mut_ptr())})?;Ok(Self(unsafe{out.assume_init()}))}
    /// Original containsKey on this map, preserving its null-key refusal and virtual equality.
    pub fn contains_key(&self,key:Option<&ObjectKey>)->Result<bool,CallbackFailure>{let mut out=false;
        checked(unsafe{native_concurrent_hash_map_sdk_contains_key(&self.0,key.map_or(std::ptr::null(),|key|key),&mut out)})?;Ok(out)}
    /// Same map's nullable lookup of the original non-null Boolean value.
    pub fn get_boolean(&self,key:Option<&ObjectKey>)->Result<Option<bool>,CallbackFailure>{
        let(mut present,mut value)=(false,false);checked(unsafe{native_concurrent_hash_map_sdk_get_boolean(
            &self.0,key.map_or(std::ptr::null(),|key|key),&mut present,&mut value)})?;Ok(present.then_some(value))}
    /// Original put, including its previous value and actual table-growth failure.
    pub fn put_boolean(&self,key:Option<&ObjectKey>,value:bool)->Result<Option<bool>,CallbackFailure>{
        let(mut present,mut old)=(false,false);checked(unsafe{native_concurrent_hash_map_sdk_put_boolean(
            &self.0,key.map_or(std::ptr::null(),|key|key),value,&mut present,&mut old)})?;Ok(present.then_some(old))}
}
fn checked(error:*mut c_void)->Result<(),CallbackFailure>{if error.is_null(){Ok(())}
    else{Err(unsafe{CallbackFailure::from_owned_handle(error)})}}
extern "C"{
    fn native_concurrent_hash_map_sdk_new(output:*mut Reference)->*mut c_void;
    fn native_concurrent_hash_map_sdk_contains_key(receiver:*const Reference,key:*const ObjectKey,output:*mut bool)->*mut c_void;
    fn native_concurrent_hash_map_sdk_get_boolean(receiver:*const Reference,key:*const ObjectKey,present:*mut bool,output:*mut bool)->*mut c_void;
    fn native_concurrent_hash_map_sdk_put_boolean(receiver:*const Reference,key:*const ObjectKey,value:bool,present:*mut bool,output:*mut bool)->*mut c_void;
}
