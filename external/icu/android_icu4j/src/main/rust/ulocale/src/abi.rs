// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ULocale's internal C boundary, shared by its original ICU module consumers.
//! Every returned result is owned; its text and nested errors remain borrowed
//! until all output/error/cleanup references are drained and it is released.
#![allow(missing_docs)]
pub use native_icu_resource_reader_abi::{Failure, Text};
use std::ffi::c_void;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Span {
    pub data: *const u16,
    pub length: usize,
}
#[repr(C)]
pub struct View {
    /// 0 success; 1 original Locale initialization; 2 field allocation;
    /// 3 Locale field protocol violation; 4 original KeyTypeData result below;
    /// 5 shared ICU4C data initialization failure (detail is UErrorCode).
    pub code: i32,
    pub detail: i32,
    pub owner_code: i32,
    pub source: *const c_void,
    pub name: Span,
    pub language: Span,
    pub script: Span,
    pub region: Span,
}
extern "C" {
    /// toLegacyType string result in View.name; null name means a real miss, not an error.
    /// Uses shared ICU4C mapping; owns no Rust resource/cleanup chain. UTF-8 value input.
    pub fn native_icu_ulocale_legacy_type(
        key: *const u16,
        key_length: usize,
        value: *const u8,
        value_length: usize,
    ) -> *mut c_void;
    /// getRegionForSupplementalData(locale, false): rg override, then country;
    /// no likely-subtags inference on this Currency path.
    pub fn native_icu_ulocale_currency_region(
        input: *const u16,
        length: usize,
        context: *mut c_void,
        receive: Text,
    );
    /// getRegionForSupplementalData, including optional shared ICU4C likely-subtags inference.
    /// Owned ULocale outcome; region is View.name, including a non-null empty string on a miss.
    pub fn native_icu_ulocale_supplemental_region(input: *const u16, length: usize,
        infer: bool) -> *mut c_void;
    pub fn native_icu_ulocale_default() -> *mut c_void;
    /// Non-null shared libcore Locale handle, borrowed for this call. Original forLocale
    /// cache/field conversion; returned outcome uses the existing drain/release contract.
    pub fn native_icu_ulocale_for_locale(source: *const c_void) -> *mut c_void;
    /// ULocale.addLikelySubtags on the actual ULocale object acquired by result_object.
    /// Null is the original argument NPE. A non-null source stays borrowed throughout;
    /// the returned outcome uses the same view/drain/release protocol, not a Locale copy.
    pub fn native_icu_ulocale_add_likely_subtags(source: *const c_void) -> *mut c_void;
    // Original category ordinal: DISPLAY=0, FORMAT=1. Same owned result/cleanup contract.
    pub fn native_icu_ulocale_default_category(category: u8) -> *mut c_void;
    /// False means absent keyword; otherwise synchronously borrows its original value.
    pub fn native_icu_ulocale_keyword_value(
        input: *const u16,
        length: usize,
        key: *const u16,
        key_length: usize,
        context: *mut c_void,
        receive: Text,
    ) -> bool;
    pub fn native_icu_ulocale_create(name: *const u16, length: usize) -> *mut c_void;
    pub fn native_icu_ulocale_view(result: *const c_void, view: *mut View);
    /// Own one reference to the actual ULocale object, not its cached name string.
    /// ICULocaleService compares these identities when invalidating its service cache.
    pub fn native_icu_ulocale_result_object(result: *const c_void) -> *const c_void;
    pub fn native_icu_ulocale_object_release(object: *const c_void);
    // Original static getters, not ULocale constructors or captured default IDs.
    pub fn native_icu_ulocale_base_name(
        name: *const u16,
        length: usize,
        context: *mut c_void,
        receive: Text,
    );
    pub fn native_icu_ulocale_raw_variant(
        name: *const u16,
        length: usize,
        context: *mut c_void,
        receive: Text,
    );
    pub fn native_icu_ulocale_raw_script(
        name: *const u16,
        length: usize,
        context: *mut c_void,
        receive: Text,
    );
    pub fn native_icu_ulocale_take_data_error(result: *mut c_void) -> *mut c_void;
    pub fn native_icu_ulocale_cleanup_next(result: *mut c_void, failure: *mut Failure) -> bool;
    pub fn native_icu_ulocale_result_drained(result: *const c_void) -> bool;
    pub fn native_icu_ulocale_result_release(result: *mut c_void) -> bool;
}
