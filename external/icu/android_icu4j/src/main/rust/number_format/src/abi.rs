// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NumberFormat's reached NUMBER/CURRENCY/PERCENT factories and original consumer boundaries.
#![allow(missing_docs)]
pub use native_icu_resource_bundle_abi::{Failure, Span};
use std::ffi::c_void;
#[repr(C)]
pub struct InstanceView {
    /// 0 success, 1 ULocale, 2 ICULocaleService, 3 Bundle locale support,
    /// 4 ICU4C UErrorCode, 5 original MissingResource, 6 invalid engine locale,
    /// 7 original NumberingSystem result; 8 original Currency result.
    pub code: i32,
    pub detail: i32,
    pub source: *const c_void,
    pub object: *mut c_void,
    pub actual_locale: Span,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct IntegerParse {
    /// 0 normal, 1 null text, 2 negative start, 3 ICU4C failure, 4 text too long.
    pub code: i32,
    pub detail: i32,
    pub found: bool,
    pub index: i32,
    pub error_index: i32,
    /// Number.intValue(), not an ICU4C saturating integer parse.
    pub value: i32,
}
extern "C" {
    /// NUMBERSTYLE instance. Null locale means original FORMAT default.
    pub fn native_icu_number_format_get(locale: *const u16, length: usize) -> *mut c_void;
    /// PERCENTSTYLE instance. Same owner/service and outcome/cleanup contract; null means
    /// original FORMAT default.
    pub fn native_icu_number_format_get_percent(locale: *const u16, length: usize) -> *mut c_void;
    /// CURRENCYSTYLE with original requested-locale Currency adjustment after clone.
    pub fn native_icu_number_format_get_currency(locale: *const u16, length: usize) -> *mut c_void;
    pub fn native_icu_number_format_instance_view(result: *const c_void, out: *mut InstanceView);
    pub fn native_icu_number_format_instance_take(result: *mut c_void) -> *mut c_void;
    pub fn native_icu_number_format_instance_take_data_error(result: *mut c_void) -> *mut c_void;
    pub fn native_icu_number_format_instance_cleanup_next(
        result: *mut c_void,
        failure: *mut Failure,
    ) -> bool;
    pub fn native_icu_number_format_instance_drained(result: *const c_void) -> bool;
    pub fn native_icu_number_format_instance_release(result: *mut c_void) -> bool;
    pub fn native_icu_number_format_release(format: *mut c_void);
    /// Original DecimalFormat cast/toPattern. Codes: 0 success; 1 original ClassCast
    /// (not a DecimalFormat); 2 engine allocation failure; 3 receiver allocation failure.
    /// Receiver copies borrowed UTF-16, without reentering this instance; false means OOM.
    pub fn native_icu_number_format_decimal_pattern(
        format: *const c_void, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, i32) -> bool,
    ) -> i32;
    pub fn native_icu_number_format_set_integer_only(format: *mut c_void, only: bool) -> i32;
    /// Keeps UTF-16 index/errorIndex independent; preserves prior errorIndex on success.
    pub fn native_icu_number_format_parse_int_value(
        format: *mut c_void,
        text: *const u16,
        length: usize,
        index: i32,
        error_index: i32,
    ) -> IntegerParse;
}
