// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless original SparseLongArray APIs. Primitive arrays live only in Frame.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
extern "C"{
    fn native_sparse_long_array_sdk_new(output:*mut Reference)->*mut c_void;
    fn native_sparse_long_array_sdk_put(input:*const Reference,key:i32,value:i64)->*mut c_void;
    fn native_sparse_long_array_sdk_clear(input:*const Reference)->*mut c_void;
}
/// One same-owner mutable primitive container, not an APP copy of its state.
pub struct SparseLongArray(Reference);
impl SparseLongArray{
    /// Constructs the same original empty primitive SparseLongArray in Frame.
    pub fn new()->Result<Self,CallbackFailure>{let mut output=MaybeUninit::uninit();unsafe{
        checked(native_sparse_long_array_sdk_new(output.as_mut_ptr()))?;Ok(Self(output.assume_init()))}}
    /// Stores the original key/value in this same mutable primitive container.
    pub fn put(&self,key:i32,value:i64)->Result<(),CallbackFailure>{unsafe{checked(native_sparse_long_array_sdk_put(&self.0,key,value))}}
    /// Clears the same original logical size without replacing its allocation.
    pub fn clear(&self)->Result<(),CallbackFailure>{unsafe{checked(native_sparse_long_array_sdk_clear(&self.0))}}
}
unsafe fn checked(failure:*mut c_void)->Result<(),CallbackFailure>{
    if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}
}
