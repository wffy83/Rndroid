// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/SparseBooleanArray.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless SparseBooleanArray API client; Framework owns its backing arrays.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};
#[derive(Clone)]
/// Same original Framework SparseBooleanArray object.
pub struct SparseBooleanArray(SharedReference);
impl SparseBooleanArray {
    /// Adopts the original array returned by a trusted SDK owner operation.
    /// # Safety
    /// The reference must be issued by the SparseBooleanArray owner, whose
    /// retain and release functions can run on any thread.
    #[doc(hidden)]
    pub unsafe fn from_issued_reference(reference: Reference) -> Self {
        Self(unsafe { SharedReference::from_owned(reference) })
    }

    /// Finds the original key index, or complemented insertion position.
    pub fn index_of_key(&self,key:i32)->Result<i32,CallbackFailure>{let mut out=0;unsafe{
        check(native_sparse_boolean_array_sdk_index_of_key(self.0.as_reference(),key,&mut out))?;}Ok(out)}
    /// Reads the original sorted key slot and target-version bounds failure.
    pub fn key_at(&self,index:i32)->Result<i32,CallbackFailure>{let mut out=0;unsafe{
        check(native_sparse_boolean_array_sdk_key_at(self.0.as_reference(),index,&mut out))?;}Ok(out)}

    /// Reads the original key lookup with its false default.
    pub fn get(&self,key:i32)->Result<bool,CallbackFailure>{let mut out=false;unsafe{
        check(native_sparse_boolean_array_sdk_get(self.0.as_reference(),key,&mut out))?;}Ok(out)}
    /// Reads the original indexed boolean slot and its bounds failure.
    pub fn value_at(&self,index:i32)->Result<bool,CallbackFailure>{let mut out=false;unsafe{
        check(native_sparse_boolean_array_sdk_value_at(self.0.as_reference(),index,&mut out))?;}Ok(out)}
    /// Inserts or replaces a value using this same original sparse array.
    pub fn put(&self,key:i32,value:bool)->Result<(),CallbackFailure>{unsafe{check(native_sparse_boolean_array_sdk_put(self.0.as_reference(),key,value))}}
    /// Calls the original empty constructor, retaining its allocation failure.
    pub fn new() -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let failure = unsafe { native_sparse_boolean_array_sdk_new(output.as_mut_ptr()) };
        if failure.is_null() {
            Ok(unsafe { Self::from_issued_reference(output.assume_init()) })
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
    /// Reads the current original number of stored entries.
    pub fn size(&self) -> Result<i32, CallbackFailure> {
        let mut output = 0;
        let failure = unsafe { native_sparse_boolean_array_sdk_size(self.0.as_reference(), &mut output) };
        if failure.is_null() {
            Ok(output)
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
}
extern "C" {
    fn native_sparse_boolean_array_sdk_index_of_key(input:*const Reference,key:i32,out:*mut i32)->*mut c_void;
    fn native_sparse_boolean_array_sdk_key_at(input:*const Reference,index:i32,out:*mut i32)->*mut c_void;
    fn native_sparse_boolean_array_sdk_get(input:*const Reference,key:i32,out:*mut bool)->*mut c_void;
    fn native_sparse_boolean_array_sdk_value_at(input:*const Reference,index:i32,out:*mut bool)->*mut c_void;
    fn native_sparse_boolean_array_sdk_put(input:*const Reference,key:i32,value:bool)->*mut c_void;
    fn native_sparse_boolean_array_sdk_new(output: *mut Reference) -> *mut c_void;
    fn native_sparse_boolean_array_sdk_size(
        input: *const Reference,
        output: *mut i32,
    ) -> *mut c_void;
}
unsafe fn check(value:*mut c_void)->Result<(),CallbackFailure>{if value.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(value))}}
