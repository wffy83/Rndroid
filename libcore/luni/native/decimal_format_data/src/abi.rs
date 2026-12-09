// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DecimalFormatData's immutable shared data and owned construction outcome.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_decimal_format_data_abi;

pub use native_icu_decimal_format_symbols_abi::{Failure, Span};
use std::ffi::c_void;
#[repr(C)]
pub struct View {
    /// 0 success; 1 NullPointerException (locale can't be null); 2 Locale tag failure;
    /// 3 ULocale; 4 Symbols; 5 NumberingSystem; 6 localized Symbols data;
    /// 7 NumberFormat; 8 DecimalFormat cast/toPattern status; 9 allocation.
    /// source borrows the original result for codes 3..7, not a flattened error.
    /// With native_icu_date_core, code100/source borrows the same Outcome's original
    /// BlockGuard Failure until its single take_error transfer or result release.
    pub code: i32,
    pub detail: i32,
    pub source: *const c_void,
    pub object: *const c_void,
    /// zero, decimal, grouping, localized pattern separator.
    pub characters: [u16; 4],
    /// percent, permille, monetary separator, monetary grouping, minus, exponent,
    /// infinity, NaN, number pattern, currency pattern, percent pattern.
    pub strings: [Span; 11],
}
extern "C" {
    pub fn native_decimal_format_data_get(locale: *const c_void) -> *mut c_void;
    pub fn native_decimal_format_data_view(result: *const c_void, view: *mut View);
    pub fn native_decimal_format_data_take_error(result: *mut c_void) -> *mut c_void;
    pub fn native_decimal_format_data_cleanup_next(result: *mut c_void, failure: *mut Failure) -> bool;
    pub fn native_decimal_format_data_release(result: *mut c_void) -> bool;
}
