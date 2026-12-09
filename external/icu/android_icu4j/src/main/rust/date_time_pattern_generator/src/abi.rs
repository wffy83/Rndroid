// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The shared ICU owner's reached DateTimePatternGenerator and long-time pattern results.
#![allow(missing_docs)]
pub use native_icu_ulocale_abi::Failure;
use std::ffi::c_void;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Span { pub data: *const u16, pub length: usize }

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct View {
    /// 0 success; 1 original ULocale; 2 invalid locale; 3 ICU4C; 4 Bundle;
    /// 5 resource query; 6 allocation.
    pub code: i32,
    pub detail: i32,
    pub query_code: i32,
    pub source: *const c_void,
    pub pattern: Span,
    pub language: Span,
    pub region: Span,
}

extern "C" {
    /// `mode=0` getBestPattern(skeleton), `mode=1` libcore Gregorian LONG time pattern.
    pub fn native_icu_date_pattern_generate(locale: *const c_void,
        skeleton: *const u16, length: usize, mode: i32,
        before_best: Option<extern "C" fn()>) -> *mut c_void;
    pub fn native_icu_date_pattern_view(result: *const c_void, output: *mut View);
    pub fn native_icu_date_pattern_take_error(result: *mut c_void) -> *mut c_void;
    pub fn native_icu_date_pattern_cleanup_next(result: *mut c_void, failure: *mut Failure) -> bool;
    pub fn native_icu_date_pattern_release(result: *mut c_void) -> bool;
}
