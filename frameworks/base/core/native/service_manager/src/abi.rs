// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/ServiceManager.java
// Copyright (C) 2007 The Android Open Source Project

//! Owner-local narrow ABI. No Rust allocation, error vtable or ServiceManager state crosses it.
use native_binder_failure_sdk::BinderFailure;
use std::ffi::c_void;

#[repr(C)]
pub struct StatusView {
    pub exception_code: i32,
    pub transaction_error: i32,
    pub service_specific_error: i32,
    pub message: *const u8,
    pub message_length: usize,
}

impl StatusView {
    /// View and its message must remain live; copies into the receiving image's allocator.
    pub unsafe fn failure(&self) -> BinderFailure {
        let bytes = if self.message_length == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(self.message, self.message_length)
        };
        BinderFailure {
            exception_code: self.exception_code,
            transaction_error: self.transaction_error,
            service_specific_error: self.service_specific_error,
            message: String::from_utf8_lossy(bytes).into_owned(),
        }
    }
}
pub type DeclarationResult = unsafe extern "C" fn(*mut c_void, *const StatusView, bool);
pub type StatusResult = unsafe extern "C" fn(*mut c_void, *const StatusView);
pub type LookupResult = unsafe extern "C" fn(*mut c_void, *const StatusView, *mut binder::unstable_api::AIBinder);
