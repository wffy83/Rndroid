// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ICU SimpleTimeZone's original final-rule object boundary.
#![allow(missing_docs)]
use std::ffi::c_void;
extern "C" {
    /// Original SimpleTimeZone(raw,id); null indicates allocation/length failure.
    pub fn native_icu_simple_fixed_create(raw: i32, id: *const u16, length: usize)
        -> *const c_void;
    pub fn native_icu_simple_fixed_release(zone: *const c_void);
    /// Borrows the same object, without acquiring another reference.
    pub fn native_icu_simple_fixed_as_timezone(
        zone: *const c_void,
    ) -> native_icu_time_zone_abi::Reference;
    pub fn native_icu_simple_fixed_weak(zone: *const c_void) -> *mut c_void;
    pub fn native_icu_simple_fixed_weak_upgrade(weak: *const c_void) -> *const c_void;
    pub fn native_icu_simple_fixed_weak_release(weak: *mut c_void);
    /// Eleven original Rules values in seconds. Returns IllegalArgument as 1.
    pub fn native_icu_simple_zone_create(
        raw: i32,
        id: *const u16,
        length: usize,
        rules: *const i32,
        output: *mut *const c_void,
    ) -> i32;
    pub fn native_icu_simple_zone_clone(zone: *const c_void) -> *const c_void;
    pub fn native_icu_simple_zone_release(zone: *const c_void);
    pub fn native_icu_simple_zone_offsets(
        zone: *const c_void,
        date: i64,
        local: bool,
        offsets: *mut i32,
    ) -> i32;
}
