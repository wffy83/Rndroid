// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/SparseIntArray.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless append to the original shared SparseIntArray.
use native_handler_runtime::CallbackFailure;
impl super::SparseIntArray{
    /// Performs the original append, including its fallback to put for order.
    pub fn append(&self,key:i32,value:i32)->Result<(),CallbackFailure>{
        extern "C"{fn native_sparse_int_array_sdk_append(object:*const native_application_abi::Reference,key:i32,value:i32)->*mut std::ffi::c_void;}
        unsafe{super::check(native_sparse_int_array_sdk_append(self.0.as_reference(),key,value))}
    }
}
