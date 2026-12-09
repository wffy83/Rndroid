// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Reached Gregorian DateFormatSymbols operations in the shared ICU module.
#![allow(missing_docs)]
pub use native_icu_ulocale_abi::Failure;
use std::ffi::c_void;
#[repr(C)]
#[derive(Debug)]
pub struct View {
    /// 0 success; 1 original ULocale; 2 invalid engine locale; 3 ICU4C status;
    /// 4 original Bundle; 5 original resource query; 6 allocation. Native code100 borrows
    /// guard::Failure in the same Outcome; take_error marks transfer and returns that slot
    /// until release. Read the returned guard exactly once before releasing the Outcome.
    pub code: i32,
    pub detail: i32,
    pub query_code: i32,
    pub source: *const c_void,
}
pub type Strings = unsafe extern "C" fn(*mut c_void, i32, i32, *const u16, i32) -> bool;
extern "C" {
    pub fn native_icu_date_symbols_gregorian(locale: *const c_void) -> *mut c_void;
    pub fn native_icu_date_symbols_view(result: *const c_void, output: *mut View);
    pub fn native_icu_date_symbols_strings(result: *const c_void, kind: i32,
        context: i32, width: i32, receiver: *mut c_void, emit: Strings) -> i32;
    pub fn native_icu_date_symbols_take_error(result: *mut c_void) -> *mut c_void;
    pub fn native_icu_date_symbols_cleanup_next(result: *mut c_void, failure: *mut Failure) -> bool;
    pub fn native_icu_date_symbols_release(result: *mut c_void) -> bool;
}
