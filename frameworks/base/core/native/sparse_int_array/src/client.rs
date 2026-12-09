// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/SparseIntArray.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless SparseIntArray API SDK, not a local map or boxed SparseArray.
use native_application_abi::{Reference, SharedReference};
#[path="append_client.rs"] mod append;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};
extern "C" {
    fn native_sparse_int_array_sdk_new(output: *mut Reference) -> *mut c_void;
    fn native_sparse_int_array_sdk_get(value: *const Reference, key: i32, missing: i32, output: *mut i32) -> *mut c_void;
    fn native_sparse_int_array_sdk_put(value: *const Reference, key: i32, incoming: i32) -> *mut c_void;
    fn native_sparse_int_array_sdk_size(value: *const Reference, output: *mut i32) -> *mut c_void;
    fn native_sparse_int_array_sdk_key_at(value: *const Reference, index: i32, output: *mut i32) -> *mut c_void;
    fn native_sparse_int_array_sdk_clear(value: *const Reference) -> *mut c_void;
}
#[derive(Clone)]
/// Original Framework SparseIntArray object, not a copied map.
pub struct SparseIntArray(SharedReference);
impl SparseIntArray {
    /// Calls the original empty constructor with its original default capacity.
    pub fn new() -> Result<Self, CallbackFailure> { let mut output = MaybeUninit::uninit(); unsafe {
        check(native_sparse_int_array_sdk_new(output.as_mut_ptr()))?; Ok(Self(SharedReference::from_owned(output.assume_init()))) } }
    /// Reads a stored value or the caller's original missing-key default.
    pub fn get(&self, key: i32, missing: i32) -> Result<i32, CallbackFailure> { let mut output = 0;
        unsafe { check(native_sparse_int_array_sdk_get(self.0.as_reference(), key, missing, &mut output))?; } Ok(output) }
    /// Inserts or replaces a value in this same sparse array.
    pub fn put(&self, key: i32, value: i32) -> Result<(), CallbackFailure> { unsafe { check(native_sparse_int_array_sdk_put(self.0.as_reference(), key, value)) } }
    /// Reads the original current entry count.
    pub fn size(&self) -> Result<i32, CallbackFailure> { let mut output = 0;
        unsafe { check(native_sparse_int_array_sdk_size(self.0.as_reference(), &mut output))?; } Ok(output) }
    /// Reads the original ordered key slot and its bounds failure.
    pub fn key_at(&self, index: i32) -> Result<i32, CallbackFailure> { let mut output = 0;
        unsafe { check(native_sparse_int_array_sdk_key_at(self.0.as_reference(), index, &mut output))?; } Ok(output) }
    /// Clears original membership while retaining the original backing arrays.
    pub fn clear(&self) -> Result<(), CallbackFailure> { unsafe { check(native_sparse_int_array_sdk_clear(self.0.as_reference())) } }
}
unsafe fn check(value: *mut c_void) -> Result<(), CallbackFailure> { if value.is_null() { Ok(()) }
    else { Err(CallbackFailure::from_owned_handle(value)) } }
