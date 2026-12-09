// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original immutable Currency object, ISO-code factory and explicit-locale symbol lookup.
#![allow(missing_docs)]
pub use native_icu_resource_bundle_abi::{Failure, Span, Text};
use std::ffi::c_void;
#[repr(C)]
pub struct View {
    /// 0 success; 1 null ISO code; 2 invalid three-letter ASCII code;
    /// 3 allocation; 4 original CurrencyDisplayInfo result (source);
    /// 5 original CurrencyMetaInfo result; 6 original null SoftCache reset.
    pub code: i32,
    pub message: Span,
    pub source: *const c_void,
    /// Borrowed immutable object; use take before outcome release to retain it.
    pub currency: *const c_void,
    pub iso: Span,
    pub symbol_is_null: bool,
    pub symbol: Span,
}
extern "C" {
    /// Protected constructor, used only by the original MeasureUnit.CURRENCY_FACTORY.
    /// No validation here; the public getInstance(String) does validation first.
    pub fn native_icu_currency_construct(
        code: *const u16,
        length: usize,
        error: *mut i32,
    ) -> *const c_void;
    pub fn native_icu_currency_for_code(code: *const u16, length: usize) -> *mut c_void;
    /// Canonical ULocale name; currency keyword precedes region lookup.
    pub fn native_icu_currency_for_locale(locale: *const u16, length: usize) -> *mut c_void;
    pub fn native_icu_currency_symbol(
        currency: *const c_void,
        locale: *const u16,
        length: usize,
    ) -> *mut c_void;
    pub fn native_icu_currency_view(result: *const c_void, view: *mut View);
    pub fn native_icu_currency_take(result: *mut c_void) -> *const c_void;
    pub fn native_icu_currency_retain(currency: *const c_void);
    pub fn native_icu_currency_release(currency: *const c_void);
    pub fn native_icu_currency_code(currency: *const c_void, context: *mut c_void, receive: Text);
    pub fn native_icu_currency_take_error(result: *mut c_void) -> *mut c_void;
    pub fn native_icu_currency_cleanup_next(result: *mut c_void, failure: *mut Failure) -> bool;
    pub fn native_icu_currency_drained(result: *const c_void) -> bool;
    pub fn native_icu_currency_result_release(result: *mut c_void) -> bool;
}
