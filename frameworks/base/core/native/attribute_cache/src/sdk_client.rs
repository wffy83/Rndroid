// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/policy/AttributeCache.java
// Copyright (C) 2007 The Android Open Source Project

//! Pure AttributeCache.init API; all process-local cache state remains in Framework.
use native_application_abi::Context;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// Original process-local singleton initialization with the actual supplied Context.
pub fn init(context:&Context)->Result<(),CallbackFailure>{
    extern "C"{fn native_attribute_cache_sdk_init(context:*const c_void)->*mut c_void;}
    let failure=unsafe{native_attribute_cache_sdk_init(context.object.as_ptr())};
    if failure.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
}
