// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/UserHandle.java
// Copyright (C) 2011 The Android Open Source Project

//! Pure original UserHandle.toString result reader, without an of() lookup.
use super::UserHandle;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

impl UserHandle {
    /// Original formatter on this SAME retained handle, not on a rebuilt identifier.
    pub fn to_string_units(&self) -> Result<Vec<u16>, CallbackFailure> {
        let mut output = Vec::new();
        unsafe {
            super::check(native_user_handle_sdk_to_string(self.as_reference(),
                (&mut output as *mut Vec<u16>).cast(), receive))?;
        }
        Ok(output)
    }
}
// API: M:java.lang.Object#toString()
unsafe extern "C" fn receive(context: *mut c_void, units: *const u16, length: usize) -> *mut c_void {
    let output = &mut *context.cast::<Vec<u16>>();
    if output.try_reserve_exact(length).is_err() {
        return native_throwable_sdk::out_of_memory_failure().into_owned_handle();
    }
    if length != 0 { output.extend_from_slice(std::slice::from_raw_parts(units, length)); }
    std::ptr::null_mut()
}
extern "C" {
    fn native_user_handle_sdk_to_string(value: *const Reference, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> *mut c_void) -> *mut c_void;
}
