// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ICUCurrencyDisplayInfoProvider's concrete instance/formatting/spacing path.
#![allow(missing_docs)]
pub use native_icu_resource_bundle_abi::{Failure, Span};
use std::ffi::c_void;
#[repr(C)]
pub struct View {
    /// 0 success (null info is valid for no-fallback missing); 1 original Bundle;
    /// 2 Reader query; 3 allocation; 4 ICUException unexpected Currencies type.
    pub code: i32,
    pub query_code: i32,
    pub detail: i32,
    pub source: *const c_void,
    pub message: Span,
    pub info: *const c_void,
    pub spacing: *const c_void,
    pub symbol_is_null: bool,
    pub symbol: Span,
    pub has_format: bool,
    pub format_iso: Span,
    pub pattern: Span,
    pub decimal: Span,
    pub grouping: Span,
}
extern "C" {
    /// locale is the original canonical ULocale name; null is ULocale.ROOT.
    pub fn native_icu_currency_display_get(
        locale: *const u16,
        length: usize,
        fallback: bool,
    ) -> *mut c_void;
    pub fn native_icu_currency_display_spacing(info: *const c_void) -> *mut c_void;
    /// Fetches the single original FormattingData cache, including symbol fallback.
    pub fn native_icu_currency_display_formatting(
        info: *const c_void,
        iso: *const u16,
        length: usize,
    ) -> *mut c_void;
    pub fn native_icu_currency_display_view(result: *const c_void, view: *mut View);
    /// Transfer output references before draining/releasing the outcome.
    pub fn native_icu_currency_display_take_info(result: *mut c_void) -> *const c_void;
    pub fn native_icu_currency_display_take_spacing(result: *mut c_void) -> *const c_void;
    pub fn native_icu_currency_display_retain(info: *const c_void);
    /// Consumes one Info reference; returns its original Bundle cleanup, if final.
    pub fn native_icu_currency_display_release(info: *const c_void) -> *mut c_void;
    pub fn native_icu_currency_display_take_error(result: *mut c_void) -> *mut c_void;
    pub fn native_icu_currency_display_cleanup_next(
        result: *mut c_void,
        failure: *mut Failure,
    ) -> bool;
    pub fn native_icu_currency_display_drained(result: *const c_void) -> bool;
    pub fn native_icu_currency_display_result_release(result: *mut c_void) -> bool;
}
