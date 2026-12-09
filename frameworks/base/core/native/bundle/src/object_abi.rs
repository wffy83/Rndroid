// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Bundle.java
// Copyright (C) 2007 The Android Open Source Project

//! Bundle's original object-reference boundary; no Rust layout crosses an image.
#![allow(missing_docs)]
use std::ffi::c_void;

/// Borrowed UTF-8 text. A class name is non-null and valid while its reference is held;
/// a Bundle key may be null. The producer guarantees valid UTF-8 for non-null text.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Text { pub data: *const u8, pub length: usize }

/// One scalar from the same Package ProviderInfo metadata query, not a second Bundle map.
/// Kinds match NativeServiceMetaData: 0 String, 1 Boolean, 2 Integer, 3 FloatBits, 4 Resource.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ProjectedMetadataScalar {
    /// Whether PackageItemInfo.metaData contains this key.
    pub present: bool,
    /// NativeServiceMetaData original kind discriminant.
    pub kind: i32,
    /// Raw integer, Boolean or float bits from the same PM query.
    pub bits: i64,
    /// Original String value; null for non-String kinds.
    pub text: Text,
}

/// BaseBundle.getInt value, malformed internal-carrier status, or owned original Log failure.
/// A boxed type mismatch is a successful zero after BaseBundle's two warning calls.
#[repr(C)]
pub struct ProjectedMetadataIntResult {
    /// BaseBundle.getInt result, including its wrong-type default zero.
    pub value: i32,
    /// Zero or BAD_VALUE for a malformed internal carrier only.
    pub status: i32,
    /// Owned Handler failure when original Throwable printing fails.
    pub failure: *mut c_void,
}

/// A Parcel status or an owned original Runtime CallbackFailure; never reconstruct a
/// callback exception from a status code or its printable description.
#[repr(C)]
pub struct ParcelResult { pub status: i32, pub failure: *mut c_void }
impl ParcelResult {
    pub const fn success() -> Self { Self { status: 0, failure: std::ptr::null_mut() } }
}

/// One original Parcelable reference. Its class owner retains all mutable object state.
/// Clone may return a DIFFERENT handle for the SAME object; do not discard that handle.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ParcelableReference { pub object: *const c_void, pub operations: *const ParcelableOps }
#[repr(C)]
pub struct ParcelableOps {
    pub clone_reference: unsafe extern "C" fn(*const c_void) -> *const c_void,
    pub release: unsafe extern "C" fn(*const c_void),
    pub class_name: unsafe extern "C" fn(*const c_void) -> Text,
    // Writes only the Parcelable body into the borrowed NDK AParcel.
    pub write: unsafe extern "C" fn(*const c_void, *mut c_void, i32) -> ParcelResult,
    pub describe_contents: unsafe extern "C" fn(*const c_void) -> i32,
}

extern "C" {
    pub fn native_bundle_object_projected_get_int(name: Text, kind: u32,
        default: i32, output: *mut i32) -> *mut c_void;
    pub fn native_bundle_object_projected_is_parcelable(name: Text, kind: u32,
        output: *mut bool) -> *mut c_void;
    pub fn native_bundle_object_projected_get_parcelable_list(name: Text, kind: u32,
        list: *const c_void, output: *mut *const c_void) -> *mut c_void;
    pub fn native_bundle_object_projected_get_boolean(name: Text, kind: u32,
        value: bool, default: bool, output: *mut bool) -> *mut c_void;
    pub fn native_bundle_object_projected_get_long(name: Text, kind: u32,
        value: i64, default: i64, output: *mut i64) -> *mut c_void;
    pub fn native_bundle_object_list_retain(object: *const c_void);
    pub fn native_bundle_object_list_release(object: *const c_void);
    pub fn native_bundle_object_list_size(object: *const c_void) -> usize;
    pub fn native_bundle_object_list_get(object: *const c_void, index: i32,
        output: *mut ParcelableReference) -> *mut c_void;
    pub fn native_bundle_object_list_write(object: *const c_void, parcel: *mut c_void) -> ParcelResult;
    pub fn native_bundle_object_list_read(parcel: *const c_void, output: *mut *const c_void) -> i32;
    pub fn native_bundle_object_put_parcelable_list(object: *const c_void, key: Text,
        values: *const ParcelableReference, length: usize, present: bool) -> *mut c_void;
    pub fn native_bundle_object_get_parcelable_list(object: *const c_void, key: Text,
        output: *mut *const c_void) -> *mut c_void;
    pub fn native_bundle_object_new() -> *const c_void;
    pub fn native_bundle_object_retain(object: *const c_void);
    pub fn native_bundle_object_release(object: *const c_void);
    pub fn native_bundle_object_copy(object: *const c_void, output: *mut *const c_void) -> i32;
    pub fn native_bundle_object_set_allow_fds(object: *const c_void, allow: bool) -> bool;
    // Parcel pointers are borrowed NDK AParcel objects, not Rust Parcel wrappers.
    pub fn native_bundle_object_read(parcel: *const c_void, output: *mut *const c_void) -> i32;
    pub fn native_bundle_object_read_original(parcel: *const c_void,
        output: *mut *const c_void) -> *mut c_void;
    pub fn native_bundle_object_get_boolean(object: *const c_void, key: Text,
        default: bool, output: *mut bool) -> *mut c_void;
    pub fn native_bundle_object_put_int(object: *const c_void, key: Text, value: i32) -> *mut c_void;
    pub fn native_bundle_object_get_int(object: *const c_void, key: Text,
        default: i32, output: *mut i32) -> *mut c_void;
    pub fn native_bundle_object_put_int_array(object: *const c_void, key: Text, values: *const i32,
        length: usize) -> *mut c_void;
    pub fn native_bundle_object_get_int_array(object: *const c_void, key: Text, output: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const i32, usize) -> bool) -> *mut c_void;
    pub fn native_bundle_object_remove(object: *const c_void, key: Text) -> *mut c_void;
    pub fn native_bundle_object_contains_key(object: *const c_void, key: Text,
        output: *mut bool) -> *mut c_void;
    pub fn native_bundle_object_write(object: *const c_void, parcel: *mut c_void) -> ParcelResult;
    pub fn native_bundle_object_put_parcelable(object: *const c_void, key: Text,
        value: *const ParcelableReference) -> *mut c_void;
    pub fn native_bundle_object_put_boolean(object: *const c_void, key: Text,
        value: bool) -> *mut c_void;
    pub fn native_bundle_object_put_string(object: *const c_void, key: Text,
        value: *const u16, length: usize) -> *mut c_void;
    pub fn native_bundle_object_get_string(object: *const c_void, key: Text, output: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> *mut c_void;
    // Success returns null for absent/null, otherwise transfers a reference to the SAME value.
    pub fn native_bundle_object_get_parcelable(object: *const c_void, key: Text,
        output: *mut ParcelableReference) -> i32;
    pub fn native_bundle_object_projected_metadata_get_int(
        key: Text, value: ProjectedMetadataScalar) -> ProjectedMetadataIntResult;
}
