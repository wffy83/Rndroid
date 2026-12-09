// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ForegroundServiceTypePolicy.java
// Copyright (C) 2022 The Android Open Source Project

//! Internal C boundary of the original Framework ForegroundServiceTypePolicy.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_fgs_type_policy_abi;

use std::ffi::c_void;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Text {
    pub data: *const u8,
    pub len: usize,
}
impl Text {
    pub fn new(s: &str) -> Self {
        Self {
            data: s.as_ptr(),
            len: s.len(),
        }
    }
    /// # Safety
    /// The non-null pointer covers len UTF-8 bytes that remain live for the chosen lifetime.
    pub unsafe fn get<'a>(self) -> &'a str {
        std::str::from_utf8(std::slice::from_raw_parts(self.data, self.len)).expect("FGS UTF-8")
    }
}
#[repr(C)]
pub struct Request {
    pub uid: i32,
    pub pid: i32,
    pub package: Text,
    pub allow_while_in_use: bool,
}
// Queries of the original Context / CompatChanges / DeviceConfig, not policy decisions.
pub const PREFLIGHT: i32 = 0;
pub const PERMISSION_OP: i32 = 1;
pub const RAW_OP: i32 = 2;
pub const CONFIG_BOOL: i32 = 3;
pub const CHANGE_ENABLED: i32 = 4;
pub const ROLE_HOLDER: i32 = 5;
pub const USB_DEVICE: i32 = 6;
pub const USB_ACCESSORY: i32 = 7;
pub const QUERY_ERROR: i64 = i64::MIN;
#[repr(C)]
pub struct Calls {
    pub query: unsafe extern "C" fn(*mut c_void, *const Request, i32, i64, Text) -> i64,
    pub error: unsafe extern "C" fn(*mut c_void, Text),
}
pub type CustomCheck =
    unsafe extern "C" fn(*mut c_void, *const Request, *const Calls, *mut c_void) -> i64;
pub type Release = unsafe extern "C" fn(*mut c_void);
pub type ResultCallback = unsafe extern "C" fn(*mut c_void, i32, i32, bool, Text);
