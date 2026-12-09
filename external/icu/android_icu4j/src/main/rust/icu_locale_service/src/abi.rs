// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ICULocaleService and LocaleKey; factory caching stays in ICUService.
#![allow(missing_docs)]
pub use native_icu_service_abi::{Factory, Key, Span};
pub use native_icu_ulocale_abi::Failure;
use std::ffi::c_void;
#[repr(C)]
pub struct KeyView {
    pub kind: i32,
    pub canonical_id: Span,
    pub current_is_null: bool,
    /// Does not contain keywords. currentLocale() adds the original keywords again.
    pub current_id: Span,
}
#[repr(C)]
pub struct View {
    /// 0 success, including original no-match; 1 original default ULocale result;
    /// 2 original factory failure; 3 original actual-locale ULocale result.
    pub code: i32,
    pub source: *const c_void,
    pub value: *const c_void,
    pub actual_locale: Span,
}
extern "C" {
    /// LocaleKeyFactory.handlesKey, after the original factory obtained its supported
    /// immutable set from ICUResourceBundle. Null key is not handled; keyword-free ID.
    pub fn native_icu_locale_service_resource_handles_key(
        key: *const Key,
        set: *const c_void,
    ) -> bool;
    pub fn native_icu_locale_service_create(factory: Factory) -> *mut c_void;
    pub fn native_icu_locale_service_release(service: *mut c_void);
    /// Input is the requested ULocale's canonical name; null means a null ULocale.
    /// validateFallbackLocale uses the GENERAL default, not the FORMAT category.
    pub fn native_icu_locale_service_get(
        service: *const c_void,
        name: *const u16,
        length: usize,
        kind: i32,
    ) -> *mut c_void;
    /// Factory-only access to the live LocaleKey received in Factory.create.
    pub fn native_icu_locale_service_key_view(key: *const Key, view: *mut KeyView);
    pub fn native_icu_locale_service_key_current_locale(key: *const Key) -> *mut c_void;
    pub fn native_icu_locale_service_view(result: *const c_void, view: *mut View);
    pub fn native_icu_locale_service_take_factory_result(result: *mut c_void) -> *mut c_void;
    pub fn native_icu_locale_service_take_data_error(result: *mut c_void) -> *mut c_void;
    pub fn native_icu_locale_service_cleanup_next(
        result: *mut c_void,
        failure: *mut Failure,
    ) -> bool;
    pub fn native_icu_locale_service_result_drained(result: *const c_void) -> bool;
    pub fn native_icu_locale_service_result_release(result: *mut c_void) -> bool;
}
