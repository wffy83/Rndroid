// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! OlsonTimeZone construction, shared immutable arrays, and offset boundary.
#![allow(missing_docs)]
pub use native_icu_resource_bundle_abi::Failure;
use std::ffi::c_void;
#[repr(C)]
pub struct View {
    pub code: i32,
    pub detail: i32,
    pub query_code: i32,
    pub source: *const c_void,
    pub zone: *const c_void,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Query {
    pub code: i32,
    pub index: i32,
    pub length: usize,
}
extern "C" {
    /// Borrows the same Olson object through TimeZone's original virtual boundary.
    pub fn native_icu_olson_as_timezone(zone: *const c_void)
        -> native_icu_time_zone_abi::Reference;
    pub fn native_icu_olson_create(
        top: *const c_void,
        resource: *const c_void,
        id: *const u16,
        length: usize,
    ) -> *mut c_void;
    pub fn native_icu_olson_view(result: *const c_void, output: *mut View);
    pub fn native_icu_olson_take(result: *mut c_void) -> *const c_void;
    pub fn native_icu_olson_take_data_error(result: *mut c_void) -> *mut c_void;
    pub fn native_icu_olson_cleanup_next(result: *mut c_void, failure: *mut Failure) -> bool;
    pub fn native_icu_olson_result_drained(result: *const c_void) -> bool;
    pub fn native_icu_olson_result_release(result: *mut c_void) -> bool;
    pub fn native_icu_olson_retain(zone: *const c_void);
    pub fn native_icu_olson_release(zone: *const c_void);
    pub fn native_icu_olson_freeze(zone: *const c_void);
    pub fn native_icu_olson_clone_thawed(zone: *const c_void) -> *const c_void;
    pub fn native_icu_olson_weak(zone: *const c_void) -> *mut c_void;
    pub fn native_icu_olson_weak_upgrade(weak: *const c_void) -> *const c_void;
    pub fn native_icu_olson_weak_release(weak: *mut c_void);
    pub fn native_icu_olson_offsets(
        zone: *const c_void,
        date: i64,
        local: bool,
        offsets: *mut i32,
    ) -> Query;
    pub fn native_icu_olson_id(
        zone: *const c_void,
        context: *mut c_void,
        text: native_icu_resource_bundle_abi::Text,
    );
}
