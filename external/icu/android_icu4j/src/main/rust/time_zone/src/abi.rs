// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ICU TimeZone inherited instant/local offset algorithm boundary.
#![allow(missing_docs)]
pub use native_thread_abi::Failure;
use std::ffi::c_void;
pub type Text = unsafe extern "C" fn(*mut c_void, *const u16, usize);
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Query {
    pub code: i32,
    pub index: i32,
    pub length: usize,
}
/// Narrow dispatch for the original TimeZone virtual clone/freeze contract.
/// Functions are infallible reference operations or the concrete original
/// clone/freeze implementation; no registry or consumer-supplied resolver.
#[repr(C)]
pub struct Operations {
    pub retain: unsafe extern "C" fn(*const c_void),
    pub release: unsafe extern "C" fn(*const c_void),
    pub is_frozen: unsafe extern "C" fn(*const c_void) -> bool,
    pub freeze: unsafe extern "C" fn(*const c_void),
    pub clone_thawed: unsafe extern "C" fn(*const c_void) -> *const c_void,
    pub id: unsafe extern "C" fn(*const c_void, *mut c_void, Text),
    pub offsets: unsafe extern "C" fn(*const c_void, i64, bool, *mut i32) -> Query,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Reference {
    pub object: *const c_void,
    pub operations: *const Operations,
}
#[repr(C)]
pub struct View {
    /// 0 success, 1 original libcore default result, 2 ZoneMeta system result,
    /// 3 ZoneMeta custom result, 4 allocation, 5 null ID.
    pub code: i32,
    pub detail: i32,
    pub source: *const c_void,
    /// Borrowed; take transfers the one owned reference.
    pub zone: Reference,
}
pub type FieldsOffset = unsafe extern "C" fn(*const c_void, *const i32, *mut i32) -> i32;
extern "C" {
    /// Original TIMEZONE_ICU factory branch; no implicit ICU4C default state.
    pub fn native_icu_timezone_get(id: *const u16, length: usize, frozen: bool) -> *mut c_void;
    /// Original default cache miss path with TZ_IMPL=ICU, the reference configuration.
    pub fn native_icu_timezone_default() -> *mut c_void;
    /// Original forULocaleOrDefault on an already converted canonical ULocale name.
    /// Uses timezone keyword when present (even empty), otherwise the original default owner.
    pub fn native_icu_timezone_for_ulocale(name: *const u16, length: usize) -> *mut c_void;
    pub fn native_icu_timezone_result_view(result: *const c_void, view: *mut View);
    pub fn native_icu_timezone_result_take(result: *mut c_void) -> Reference;
    pub fn native_icu_timezone_result_take_data_error(result: *mut c_void) -> *mut c_void;
    pub fn native_icu_timezone_result_take_libcore_failure(result: *mut c_void) -> *const c_void;
    pub fn native_icu_timezone_result_cleanup_next(
        result: *mut c_void,
        failure: *mut Failure,
    ) -> bool;
    pub fn native_icu_timezone_result_release(result: *mut c_void) -> bool;
    /// Borrows a concrete TimeZone reference or null; stores frozen or defensive clone.
    /// Returns 1 if a concrete clone allocation failed; leaves the cache unchanged.
    pub fn native_icu_timezone_set_default(zone: *const Reference) -> i32;
    /// Internal volatile snapshot only. Null means uninitialized, not a default fallback.
    /// A non-null result owns one concrete reference, released through its original operations.
    pub fn native_icu_timezone_default_cached() -> Reference;
    pub fn native_icu_timezone_base_offsets(
        zone: *const c_void,
        raw: i32,
        date: i64,
        local: bool,
        fields_offset: FieldsOffset,
        offsets: *mut i32,
    ) -> i32;
}
