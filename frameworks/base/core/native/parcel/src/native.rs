// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Language boundary for the original android_os_Parcel.cpp JNI bodies.
use std::ffi::c_void;

// ABI-INTEROP: Parcel.java's former JNI boundary. Every pointer is an existing
// libbinder_ndk AParcel carrier around the original, single libbinder Parcel.
extern "C" {
    pub(super) fn native_parcel_create(native: *mut c_void) -> *mut c_void;
    pub(super) fn native_parcel_platform(parcel: *mut c_void) -> *mut c_void;
    pub(super) fn native_parcel_destroy_carrier(parcel: *mut c_void);
    pub(super) fn native_parcel_free_buffer(parcel: *mut c_void);
    pub(super) fn native_parcel_mark_for_binder(parcel: *mut c_void, binder: *mut c_void);
    pub(super) fn native_parcel_data_capacity(parcel: *const c_void) -> i32;
    pub(super) fn native_parcel_data_avail(parcel: *const c_void) -> i32;
    pub(super) fn native_parcel_set_data_size(parcel: *mut c_void, size: i32) -> i32;
    pub(super) fn native_parcel_set_data_capacity(parcel: *mut c_void, size: i32) -> i32;
    pub(super) fn native_parcel_set_data_position(parcel: *mut c_void, position: i32);
    pub(super) fn native_parcel_is_for_rpc(parcel: *const c_void) -> bool;
    pub(super) fn native_parcel_global_alloc_size() -> i64;
    pub(super) fn native_parcel_global_alloc_count() -> i64;
    pub(super) fn native_parcel_open_ashmem_size(parcel: *const c_void) -> i64;
    pub(super) fn native_parcel_marshall(
        parcel: *const c_void,
        context: *mut c_void,
        allocate: unsafe extern "C" fn(*mut c_void, usize) -> *mut u8,
    ) -> i32;
    pub(super) fn native_parcel_unmarshall(
        parcel: *mut c_void,
        bytes: *const u8,
        length: i32,
    ) -> i32;
    pub(super) fn native_parcel_append_from(
        parcel: *mut c_void,
        other: *const c_void,
        offset: i32,
        length: i32,
    ) -> i32;
    // Original compareData is declared non-const in C++, but its audited body
    // reads only. The boundary adapts that declaration; both views stay shared
    // and may identify the same native Parcel, without two mutable NDK views.
    pub(super) fn native_parcel_compare_data(parcel: *const c_void, other: *const c_void) -> i32;
    pub(super) fn native_parcel_compare_range(
        parcel: *const c_void,
        offset: i32,
        other: *const c_void,
        other_offset: i32,
        length: i32,
        same: *mut bool,
    ) -> i32;
    pub(super) fn native_parcel_write_double(parcel: *mut c_void, value: f64) -> i32;
    pub(super) fn native_parcel_read_double(parcel: *const c_void) -> f64;
    pub(super) fn native_parcel_write_blob(
        parcel: *mut c_void,
        bytes: *const u8,
        length: usize,
    ) -> i32;
    pub(super) fn native_parcel_read_blob(
        parcel: *const c_void,
        context: *mut c_void,
        allocate: unsafe extern "C" fn(*mut c_void, usize) -> *mut u8,
    ) -> i32;
    pub(super) fn native_parcel_read_byte_array(
        parcel: *const c_void,
        bytes: *mut u8,
        length: usize,
    ) -> i32;
}
