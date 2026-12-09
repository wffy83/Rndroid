// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ZoneMeta's original frozen system-zone factory; returned zone is an Olson handle.
#![allow(missing_docs)]
pub use native_icu_resource_bundle_abi::Failure;
use std::ffi::c_void;
#[repr(C)]
pub struct CustomView {
    /// 0 normal (valid=false for unrecognized ID), 1 NumberFormat result,
    /// 2 ICU4C setter failure, 3 NumberFormat parse error, 4 allocation.
    pub code: i32,
    pub detail: i32,
    /// Underlying IntegerParse detail, including the original ICU4C error code.
    pub parse_detail: i32,
    pub source: *const c_void,
    pub valid: bool,
    /// Original sign/hour/minute/second fields, not a normalized or system ID.
    pub fields: [i32; 4],
    /// Owned frozen SimpleTimeZone for custom_zone; null for parse_custom.
    pub zone: *const c_void,
}
#[repr(C)]
pub struct View {
    /// 0 normal (null zone is unknown), 1 original Bundle, 2 Query, 3 allocation,
    /// 4 original Olson result, 5 ICUException resetting a null cache entry.
    pub code: i32,
    pub detail: i32,
    pub query_code: i32,
    pub zone: *const c_void,
    pub source: *const c_void,
}
extern "C" {
    pub fn native_icu_zone_meta_parse_custom(id: *const u16, length: usize) -> *mut c_void;
    pub fn native_icu_zone_meta_custom_zone(id: *const u16, length: usize) -> *mut c_void;
    pub fn native_icu_zone_meta_custom_take_zone(result: *mut c_void) -> *const c_void;
    pub fn native_icu_zone_meta_custom_view(result: *const c_void, view: *mut CustomView);
    pub fn native_icu_zone_meta_custom_take_data_error(result: *mut c_void) -> *mut c_void;
    pub fn native_icu_zone_meta_custom_cleanup_next(
        result: *mut c_void,
        failure: *mut Failure,
    ) -> bool;
    pub fn native_icu_zone_meta_custom_release(result: *mut c_void) -> bool;
    pub fn native_icu_zone_meta_custom_drained(result: *const c_void) -> bool;
    pub fn native_icu_zone_meta_system(id: *const u16, length: usize) -> *mut c_void;
    pub fn native_icu_zone_meta_view(result: *const c_void, view: *mut View);
    pub fn native_icu_zone_meta_take(result: *mut c_void) -> *const c_void;
    pub fn native_icu_zone_meta_take_data_error(result: *mut c_void) -> *mut c_void;
    pub fn native_icu_zone_meta_cleanup_next(result: *mut c_void, failure: *mut Failure) -> bool;
    pub fn native_icu_zone_meta_result_release(result: *mut c_void) -> bool;
    pub fn native_icu_zone_meta_result_drained(result: *const c_void) -> bool;
}
