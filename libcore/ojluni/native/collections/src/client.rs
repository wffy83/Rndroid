// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless Collections SDK over the original Core collections and algorithms.
#[path = "empty_list_client.rs"]
mod empty_list;
pub use empty_list::EmptyList;
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use native_identity_hash_map_client::IdentityHashMap;
use std::{ffi::c_void, marker::PhantomData, mem::MaybeUninit, rc::Rc};
/// Reference to the original Core Collections empty-map singleton.
#[derive(Clone)]
pub struct EmptyMap(SharedReference);
impl Default for EmptyMap {
    fn default() -> Self { Self::new() }
}
impl EmptyMap{
    /// Acquires the same original empty-map singleton.
    pub fn new()->Self{extern "C"{fn native_collections_sdk_empty_map(output:*mut Reference);}
        unsafe{let mut value=MaybeUninit::uninit();native_collections_sdk_empty_map(value.as_mut_ptr());Self(SharedReference::from_owned(value.assume_init()))}}
    /// Returns the supplied default through the original empty-map operation.
    pub fn get_or_default_int(&self,key:Option<&Reference>,default:i32)->Result<i32,CallbackFailure>{
        extern "C"{fn native_collections_sdk_empty_map_get_int(value:*const Reference,key:*const Reference,
            default:i32,output:*mut i32)->*mut c_void;}
        unsafe{let mut value=default;check(native_collections_sdk_empty_map_get_int(self.0.as_reference(),
            key.map_or(std::ptr::null(),|key|key),default,&mut value))?;Ok(value)}
    }
}
/// MAIN-only set backed by the same original Core IdentityHashMap.
pub struct SetFromMap(Reference, PhantomData<Rc<()>>);
impl SetFromMap {
    /// Creates the original map-backed set, requiring the supplied map to be empty.
    pub fn new(map: &IdentityHashMap) -> Result<Self, CallbackFailure> { let mut output = MaybeUninit::uninit(); unsafe {
        check(native_collections_sdk_new_set_from_map(map.as_reference(), output.as_mut_ptr()))?;
        Ok(Self(output.assume_init(), PhantomData)) } }
    /// # Safety
    /// Original MAIN key/hash and any separately owned data source through store and release RETURN.
    pub unsafe fn add(&self, value: Option<&Reference>, identity_hash: i32, source: Option<&Reference>) -> Result<bool, CallbackFailure> {
        let mut output = false; check(native_collections_sdk_set_add_v2(&self.0, value.map_or(std::ptr::null(), |value| value), identity_hash, source.map_or(std::ptr::null(), |source| source), &mut output))?; Ok(output)
    }
    /// Removes the original nullable object from the same backing map.
    /// # Safety
    /// Supply the actual MAIN allocation, its identity hash and independent code.
    /// Keep its enclosing field source live through removal and release RETURN.
    pub unsafe fn remove(&self, value: Option<&Reference>, identity_hash: i32) -> Result<bool, CallbackFailure> {
        let mut output = false; check(native_collections_sdk_set_remove(&self.0, value.map_or(std::ptr::null(), |value| value), identity_hash,  &mut output))?; Ok(output)
    }
    /// Returns the original backing map's live size.
    pub fn size(&self) -> Result<i32, CallbackFailure> { let mut output = 0; unsafe { check(native_collections_sdk_set_size(&self.0, &mut output))?; } Ok(output) }
    /// Tests membership of the original nullable object in the same backing map.
    /// # Safety
    /// Supply the actual MAIN allocation, matching identity hash and code, with
    /// its original enclosing source retained through the call and release RETURN.
    pub unsafe fn contains(&self, value: Option<&Reference>, identity_hash: i32) -> Result<bool, CallbackFailure> {
        let mut output = false; check(native_collections_sdk_set_contains(&self.0, value.map_or(std::ptr::null(), |value| value), identity_hash,  &mut output))?; Ok(output)
    }
}
unsafe fn check(error: *mut c_void) -> Result<(), CallbackFailure> { if error.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(error)) } }
extern "C" {
    fn native_collections_sdk_new_set_from_map(map: *const Reference, output: *mut Reference) -> *mut c_void;
    fn native_collections_sdk_set_add_v2(value: *const Reference, object: *const Reference, identity_hash: i32, source: *const Reference, output: *mut bool) -> *mut c_void;
    fn native_collections_sdk_set_remove(value: *const Reference, object: *const Reference, identity_hash: i32,  output: *mut bool) -> *mut c_void;
    fn native_collections_sdk_set_size(value: *const Reference, output: *mut i32) -> *mut c_void;
    fn native_collections_sdk_set_contains(value: *const Reference, object: *const Reference, identity_hash: i32,  output: *mut bool) -> *mut c_void;
}

/// Original Collections.reverse on the same Core resident ArrayList.
/// # Safety
/// List values are original resident producers or local-cap metadata; caller's
/// real list field source remains live while references move, including errors.
pub unsafe fn reverse_array_list(list:&native_array_list_client::ResidentArrayList)->Result<(),CallbackFailure>{
    extern "C"{fn native_collections_sdk_reverse_array_list(list:*const Reference)->*mut c_void;}
    check(native_collections_sdk_reverse_array_list(list.as_reference()))
}
mod unmodifiable_list_client;
pub use unmodifiable_list_client::UnmodifiableList;
mod sort_list_client;
pub use sort_list_client::sort_resident_pure;
