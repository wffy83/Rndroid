// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CurrencyData.CurrencySpacingInfo and its shared mutable symbol rows.
#![allow(missing_docs)]
use std::ffi::c_void;
pub type Text = unsafe extern "C" fn(*mut c_void, *const u16, usize);
extern "C" {
    /// Each create/default/row call returns one owned reference.
    pub fn native_icu_currency_spacing_create() -> *const c_void;
    pub fn native_icu_currency_spacing_default() -> *const c_void;
    pub fn native_icu_currency_spacing_retain(info: *const c_void);
    pub fn native_icu_currency_spacing_release(info: *const c_void);
    /// Type indices are BEFORE=0 and AFTER=1, not consumer-defined categories.
    pub fn native_icu_currency_spacing_mark(info: *const c_void, side: usize);
    pub fn native_icu_currency_spacing_present(info: *const c_void, side: usize) -> bool;
    pub fn native_icu_currency_spacing_row(info: *const c_void, side: usize) -> *const c_void;
    pub fn native_icu_currency_spacing_row_retain(row: *const c_void);
    /// String[].clone: new row identity, initially sharing its immutable strings.
    pub fn native_icu_currency_spacing_row_clone(row: *const c_void) -> *const c_void;
    pub fn native_icu_currency_spacing_row_release(row: *const c_void);
    /// Returns false for null; callbacks borrow a retained string with no row lock held.
    pub fn native_icu_currency_spacing_get(
        row: *const c_void,
        pattern: usize,
        context: *mut c_void,
        receive: Text,
    ) -> bool;
    /// 0 success, 1 allocation. Null text is an actual null cell. only_if_null is
    /// CurrencySpacingInfo.setSymbolIfNull; false is a consumer's array assignment.
    /// Pattern indices: CURRENCY_MATCH=0, SURROUNDING_MATCH=1, INSERT_BETWEEN=2.
    pub fn native_icu_currency_spacing_set(
        row: *const c_void,
        pattern: usize,
        text: *const u16,
        length: usize,
        only_if_null: bool,
    ) -> i32;
}
