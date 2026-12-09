// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CurrencyMetaInfo singleton and selected region-filtered currencies API.
#![allow(missing_docs)]
pub use native_icu_currency_meta_data_abi::{Failure, Strings};
use std::ffi::c_void;
#[repr(C)]
pub struct View {
    /// 0 success (has_data=false is original base fallback); 1 original concrete
    /// query error; 2 singleton read during recursive construction (null impl);
    /// 3 suspended ICUBinary fatal outcome, not a caught Throwable or fallback.
    pub code: i32,
    pub source: *const c_void,
    pub has_data: bool,
}
extern "C" {
    pub fn native_icu_currency_meta_region(
        region: *const u16,
        length: usize,
        tender: bool,
    ) -> *mut c_void;
    pub fn native_icu_currency_meta_view(result: *const c_void, view: *mut View);
    pub fn native_icu_currency_meta_list(
        result: *const c_void,
        context: *mut c_void,
        receive: Strings,
    );
    pub fn native_icu_currency_meta_take_error(result: *mut c_void) -> *mut c_void;
    pub fn native_icu_currency_meta_cleanup_next(
        result: *mut c_void,
        failure: *mut Failure,
    ) -> bool;
    pub fn native_icu_currency_meta_drained(result: *const c_void) -> bool;
    pub fn native_icu_currency_meta_result_release(result: *mut c_void) -> bool;
}
