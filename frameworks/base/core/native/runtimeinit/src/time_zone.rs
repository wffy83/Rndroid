// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/os/RuntimeInit.java
// Copyright (C) 2006 The Android Open Source Project

//! RuntimeInit.commonInit's time-zone statement, after original uncaught handlers.
//! This does not publish commonInit readiness or move installation before fork.
#![allow(missing_docs)]
#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
use native_utf16::EncodeUtf16 as _;
use crate::native_runtime_hooks_abi::{Failure, Supplier, Text};
use std::ffi::c_void;
unsafe extern "C" fn release(_: *mut c_void) {}
unsafe extern "C" fn destroy(error: *mut c_void) {
    drop(Box::from_raw(
        error.cast::<native_system_properties::Error>(),
    ));
}
unsafe extern "C" fn describe(
    error: *const c_void,
    context: *mut c_void,
    text: native_block_guard_abi::Text,
) {
    let message = (*error.cast::<native_system_properties::Error>()).to_string();
    text(context, message.as_ptr(), message.len());
}
unsafe extern "C" fn get(_: *mut c_void, context: *mut c_void, text: Text) -> Failure {
    match native_system_properties::get("persist.sys.timezone") {
        Ok(value) => {
            let value: Vec<u16> = value.to_utf16_vec();
            text(context, value.as_ptr(), value.len());
            Failure::success()
        }
        Err(error) => Failure {
            runtime_exception: 0, // Property failure carrier has no Throwable readout yet.
            payload: Box::into_raw(Box::new(error)).cast(),
            destroy: Some(destroy),
            describe: Some(describe),
            ..Failure::success()
        },
    }
}
pub(super) fn install_time_zone_supplier() -> crate::native_runtime_hooks_abi::UncaughtFailure {
    unsafe {
        let supplier = crate::native_runtime_hooks_abi::native_runtime_hooks_supplier_create(Supplier {
            context: std::ptr::null_mut(),
            get,
            release,
        });
        let result =
            crate::native_runtime_hooks_abi::native_runtime_hooks_set_time_zone_supplier(supplier);
        crate::native_runtime_hooks_abi::native_runtime_hooks_supplier_release(supplier);
        result
    }
}
