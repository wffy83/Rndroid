// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Resources.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless string-argument formatting call into the same Resources owner as raw getString.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::ffi::c_void;
use native_resources_read_abi::{ReadFailure, ResourceReadError};
type Receive = unsafe extern "C" fn(*mut c_void, *const u8, usize);
extern "C" {
    fn native_resources_system_string_argument(id: u32, value: *const u16, length: usize,
        receive: Receive, context: *mut c_void, failure: *const ReadFailure) -> bool;
    fn native_resources_package_string_argument(handle: *const c_void, id: u32,
        value: *const u16, length: usize, receive: Receive, context: *mut c_void,
        failure: *const ReadFailure) -> bool;
}
pub(super) fn string_argument(handle: Option<*const c_void>, id: u32, value: &str) -> Result<String, ResourceReadError> {
    let units: Vec<u16> = value.to_utf16_vec();
    let mut result = None::<String>;
    let mut error = None;
    unsafe extern "C" fn receive(context: *mut c_void, value: *const u8, size: usize) {
        *context.cast::<Option<String>>() = Some(std::str::from_utf8(std::slice::from_raw_parts(value, size))
            .expect("Resources owner UTF-8").to_owned());
    }
    let context = (&mut result as *mut Option<String>).cast();
    let ok = unsafe { match handle {
        Some(handle) => native_resources_package_string_argument(handle, id, units.as_ptr(), units.len(), receive, context, &ReadFailure::receiver(&mut error)),
        None => native_resources_system_string_argument(id, units.as_ptr(), units.len(), receive, context, &ReadFailure::receiver(&mut error)),
    }};
    if ok { Ok(result.expect("successful Resources formatted string callback")) }
    else { Err(error.expect("Resources supplied its original format failure")) }
}
