// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Concrete ICUCurrencyMetaInfo constructor and region-filtered CurrencyCollector.
#![allow(missing_docs)]
pub use native_icu_resource_bundle_abi::{Failure, Span, Strings};
use std::ffi::c_void;
#[repr(C)]
pub struct View {
    /// 0 success; 1 original Bundle result; 2 value query; 3 allocation;
    /// 4 original null receiver (detail: regionInfo=0, record=1, id=2).
    pub code: i32,
    pub query_code: i32,
    pub detail: i32,
    pub source: *const c_void,
    pub instance: *const c_void,
}
extern "C" {
    pub fn native_icu_currency_meta_data_create() -> *mut c_void;
    pub fn native_icu_currency_meta_data_take(result: *mut c_void) -> *const c_void;
    /// Instance is exclusively owned by the original CurrencyMetaInfo singleton.
    pub fn native_icu_currency_meta_data_release(instance: *const c_void) -> *mut c_void;
    pub fn native_icu_currency_meta_data_region(
        instance: *const c_void,
        region: *const u16,
        length: usize,
        tender: bool,
    ) -> *mut c_void;
    pub fn native_icu_currency_meta_data_view(result: *const c_void, view: *mut View);
    pub fn native_icu_currency_meta_data_list(
        result: *const c_void,
        context: *mut c_void,
        receive: Strings,
    );
    pub fn native_icu_currency_meta_data_take_error(result: *mut c_void) -> *mut c_void;
    pub fn native_icu_currency_meta_data_cleanup_next(
        result: *mut c_void,
        failure: *mut Failure,
    ) -> bool;
    pub fn native_icu_currency_meta_data_drained(result: *const c_void) -> bool;
    pub fn native_icu_currency_meta_data_result_release(result: *mut c_void) -> bool;
}
