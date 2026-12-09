// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Resources.java
// Copyright (C) 2006 The Android Open Source Project

//! Resources.getString(id, String argument): formatting remains in Resources/libcore.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use std::ffi::c_void;
use native_handler_runtime::CallbackFailure;
use native_resources_read_abi::ReadFailure;
pub(super) unsafe fn format(raw: String, argument: *const u16, length: usize,
    callback: unsafe extern "C" fn(*mut c_void, *const u8, usize), context: *mut c_void,
    failure: *const ReadFailure) -> bool {
    let argument = if argument.is_null() { None } else { Some(std::slice::from_raw_parts(argument, length)) };
    let result = crate::native_formatter_strings::format_lowercase_strings(&raw.to_utf16_vec(), &[argument])
        .map_err(CallbackFailure::new).and_then(|value|
            String::from_utf16(&value).map_err(CallbackFailure::new));
    match result {
        Ok(value) => { callback(context, value.as_ptr(), value.len()); true },
        Err(cause) => {
            super::package_resources::read_failure(super::original_resource_error(cause), &*failure);
            false
        },
    }
}
/// # Safety
/// Borrowed nullable UTF-16 String argument and synchronous original failure sink.
#[no_mangle]
pub unsafe extern "C" fn native_resources_system_string_argument(id: u32, argument: *const u16,
    length: usize, callback: unsafe extern "C" fn(*mut c_void, *const u8, usize), context: *mut c_void,
    failure: *const ReadFailure) -> bool {
    let raw = super::ensure_system().map_err(super::original_resource_error)
        .and_then(|system| super::resource_string(
            &native_framework_resources::ResourceAssets::from(system.assets.clone()), id));
    match raw { Ok(raw) => format(raw, argument, length, callback, context, failure),
        Err(cause) => { super::package_resources::read_failure(cause, &*failure); false } }
}
