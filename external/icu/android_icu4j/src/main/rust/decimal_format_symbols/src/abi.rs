// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DecimalFormatSymbols locale data and its separately owned initialized instances.
#![allow(missing_docs)]
pub use native_icu_resource_bundle_abi::{Failure, Span};
use std::ffi::c_void;
#[repr(C)]
pub struct View {
    /// 0 success; 1 original NumberingSystem; 2 original Bundle;
    /// 3 ReaderValue query; 4 allocation; 5 original ULocale;
    /// 6 original SYMBOL_DEFAULTS array bounds (detail=index);
    /// 7 shared ICU4C resource status (detail); 8 invalid engine locale input.
    pub code: i32,
    pub detail: i32,
    pub query_code: i32,
    pub source: *const c_void,
    pub data: *const c_void,
    pub valid_locale: Span,
    pub digits: [Span; 10],
    pub symbols: [Span; 14],
}
#[repr(C)]
pub struct InstanceResult {
    /// 0 success; 1 original data View; 2 original CurrencyDisplayInfo View;
    /// 3 original Currency View; 4 allocation; 5 invalid spacing index.
    pub code: i32,
    pub detail: i32,
    pub source: *const c_void,
    pub message: Span,
    pub object: *const c_void,
}
#[repr(C)]
pub struct SnapshotView {
    pub requested_locale: Span,
    pub valid_locale: Span,
    pub actual_locale: Span,
    pub digit_strings: [Span; 10],
    pub digits: [u16; 10],
    pub code_point_zero: i32,
    /// Original order: decimal, group, percent, minus, plus, exponent, permille,
    /// infinity, NaN, monetary decimal/group, exponent multiplication, approximate.
    pub strings: [Span; 13],
    /// decimal, group, percent, minus, plus, permille, monetary decimal/group.
    pub characters: [u16; 8],
    pub pattern_separator: u16,
    pub digit: u16,
    pub pad_escape: u16,
    pub significant_digit: u16,
    pub currency: *const c_void,
    pub international_currency_symbol: Span,
    pub currency_symbol: Span,
    pub currency_pattern_is_null: bool,
    pub currency_pattern: Span,
    /// Borrowed row references pinned by this snapshot. Do not assign through these
    /// references as a Symbols setter: setPatternForCurrencySpacing clones a row first.
    pub spacing: [*const c_void; 2],
}
extern "C" {
    /// Original DecimalFormatSymbols(ULocale), ns=null, with canonical ULocale name.
    /// requestedLocale's Java representation is not separately materialized.
    pub fn native_icu_decimal_symbols_create(locale: *const u16, length: usize) -> *mut c_void;
    pub fn native_icu_decimal_symbols_result_view(result: *const c_void, view: *mut InstanceResult);
    pub fn native_icu_decimal_symbols_take(result: *mut c_void) -> *const c_void;
    pub fn native_icu_decimal_symbols_retain(object: *const c_void);
    pub fn native_icu_decimal_symbols_release(object: *const c_void);
    /// Original shallow clone: independent object fields, shared arrays until mutation.
    pub fn native_icu_decimal_symbols_clone(object: *const c_void) -> *const c_void;
    /// Pin immutable field values for internal consumers; no callback runs under a field lock.
    pub fn native_icu_decimal_symbols_snapshot(object: *const c_void) -> *mut c_void;
    pub fn native_icu_decimal_symbols_snapshot_view(
        snapshot: *const c_void,
        view: *mut SnapshotView,
    );
    pub fn native_icu_decimal_symbols_snapshot_release(snapshot: *mut c_void);
    pub fn native_icu_decimal_symbols_set_spacing(
        object: *const c_void,
        item: i32,
        before: bool,
        text: *const u16,
        length: usize,
    ) -> *mut c_void;
    pub fn native_icu_decimal_symbols_take_error(result: *mut c_void) -> *mut c_void;
    pub fn native_icu_decimal_symbols_cleanup_next(
        result: *mut c_void,
        failure: *mut Failure,
    ) -> bool;
    pub fn native_icu_decimal_symbols_result_drained(result: *const c_void) -> bool;
    pub fn native_icu_decimal_symbols_result_release(result: *mut c_void) -> bool;
    /// Input is a canonical ULocale name. Implements the reached ns=null cache lookup.
    /// All output views borrow this owned result until drained and released.
    pub fn native_icu_decimal_symbols_data(locale: *const u16, length: usize) -> *mut c_void;
    pub fn native_icu_decimal_symbols_data_for_numbering(
        locale: *const u16, length: usize, numbers: *const u16, numbers_length: usize,
    ) -> *mut c_void;
    pub fn native_icu_decimal_symbols_data_view(result: *const c_void, output: *mut View);
    pub fn native_icu_decimal_symbols_data_take_error(result: *mut c_void) -> *mut c_void;
    pub fn native_icu_decimal_symbols_data_cleanup_next(
        result: *mut c_void,
        failure: *mut Failure,
    ) -> bool;
    pub fn native_icu_decimal_symbols_data_drained(result: *const c_void) -> bool;
    pub fn native_icu_decimal_symbols_data_release(result: *mut c_void) -> bool;
}
