// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/UserHandle.java
// Copyright (C) 2011 The Android Open Source Project

//! UserHandle.toString's original owner formatter and synchronous text result.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// Reads the original receiver and transfers its text synchronously.
/// # Safety
/// Receiver is a live canonical UserHandle; receive/context accept borrowed UTF-16.
// API: M:java.lang.Object#toString()
#[no_mangle]
pub unsafe extern "C" fn native_user_handle_sdk_to_string(value: *const Reference,
    context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> *mut c_void) -> *mut c_void {
    let Some(input) = value.as_ref() else {
        return native_throwable_sdk::null_pointer_failure().into_owned_handle();
    };
    let result = (|| {
        let original = super::original(input).ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidData,
                "canonical Frame UserHandle issuer required")))?;
        let text = original.to_string_units()?;
        let failure = receive(context, text.as_ptr(), text.len());
        if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
    })();
    result
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
