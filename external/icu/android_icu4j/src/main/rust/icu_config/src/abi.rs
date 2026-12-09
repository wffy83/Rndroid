// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ICUConfig's original module Properties and live System override order.
#![allow(missing_docs)]
use std::ffi::c_void;
#[repr(C)]
pub struct View {
    /// 0 success; 1 original System.Access (detail=code); 2 original Properties.LoadResult.
    pub code: i32,
    pub detail: i32,
    pub is_null: bool,
    pub value: *const u16,
    pub length: usize,
}
extern "C" {
    pub fn native_icu_config_get(
        key: *const u16,
        length: usize,
        fallback: *const u16,
        fallback_length: usize,
    ) -> *mut c_void;
    pub fn native_icu_config_view(result: *const c_void, output: *mut View);
    pub fn native_icu_config_release(result: *mut c_void);
}
