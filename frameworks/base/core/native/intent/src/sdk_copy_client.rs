// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/Intent.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless original Intent copy API SDK; setFlags uses its existing SDK method.
use native_handler_runtime::CallbackFailure;
impl super::Intent{
    /// Original Intent(Intent) copy constructor, including its null-source error.
    /// The owner copies the original fields; it does not reuse the source identity.
    pub fn copy_from(source:Option<&Self>)->Result<Self,CallbackFailure>{
        extern "C"{fn native_intent_sdk_copy(source:*const native_application_abi::Reference,out:*mut native_application_abi::Reference)->*mut std::ffi::c_void;}
        let mut out=std::mem::MaybeUninit::uninit();super::complete(unsafe{native_intent_sdk_copy(
            source.map_or(std::ptr::null(),|source|source.as_reference()),out.as_mut_ptr())})?;
        Ok(unsafe{Self::from_owned_reference(out.assume_init())})
    }
}
