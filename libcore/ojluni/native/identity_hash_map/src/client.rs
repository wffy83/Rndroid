// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless MAIN SDK of the same original Core IdentityHashMap object.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, marker::PhantomData, mem::MaybeUninit, rc::Rc};
#[derive(Clone)]
/// Original MAIN map reference; cloning preserves its actual identity and owner.
pub struct IdentityHashMap(Reference, PhantomData<Rc<()>>);
impl IdentityHashMap {
    /// Original default constructor and its fallible initial table allocation.
    pub fn new() -> Result<Self, CallbackFailure> { let mut output = MaybeUninit::uninit(); let error = unsafe { native_identity_hash_map_sdk_new(output.as_mut_ptr()) };
        if error.is_null() { Ok(Self(unsafe { output.assume_init() }, PhantomData)) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) } }
    /// Borrows this same map without another constructor or keySet allocation.
    pub fn as_reference(&self) -> &Reference { &self.0 }
}
extern "C" { fn native_identity_hash_map_sdk_new(output: *mut Reference) -> *mut c_void; }
