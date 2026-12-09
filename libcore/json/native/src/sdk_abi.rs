// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Stable resident references for the selected original org.json APIs.

#[cfg(not(native_framework_libcore))]
extern crate self as native_json_sdk_abi;

use std::ffi::c_void;
/// Same owned Runtime failure, with JSONException membership declared by its producer.
#[repr(C)]
pub struct Failure {
    /// Original owned failure handle, null on success.
    pub original: *mut c_void,
    /// True only for the original JSONException producer, never inferred from text.
    pub is_json: bool,
}
impl Failure {
    /// Successful completion, with no Throwable reference to release.
    pub const NONE: Self = Self { original: std::ptr::null_mut(), is_json: false };
}
/// One owned JSON value from its original producer; its native layout remains opaque.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ValueReference {
    /// Original producer's value reference.
    pub data: *mut c_void,
    /// Original selected class kind: null hole, NULL, Boolean, Integer, Long, Double,
    /// String, JSONArray or JSONObject (0 through 8 respectively).
    pub kind: u32,
    /// Resident operations supplied by the allocating producer.
    pub operations: *const ValueOperations,
}
impl ValueReference {
    /// No value; used only when an operation transfers a failure.
    pub const EMPTY: Self = Self { data: std::ptr::null_mut(), kind: 0, operations: std::ptr::null() };
}
/// Value getter/constructor result, with exactly one owned result or original failure.
#[repr(C)]
pub struct ValueResult {
    /// Owned result on success.
    pub value: ValueReference,
    /// Original failure on error.
    pub failure: Failure,
}
/// Original Boolean/int coercion completion.
#[repr(C)]
pub struct IntegerResult {
    /// Valid only on success.
    pub value: i32,
    /// Original failure on error.
    pub failure: Failure,
}
/// Owned UTF-16 String result; null and empty remain distinct.
#[repr(C)]
pub struct TextResult {
    /// Borrowed units, protected by `owner` until release.
    pub data: *const u16,
    /// Number of UTF-16 units, not scalar values.
    pub length: usize,
    /// Opaque original producer backing, or null for a null String.
    pub owner: *mut c_void,
    /// Releases only this producer-issued String backing.
    pub release: unsafe extern "C" fn(*mut c_void),
    /// The original toString returned null, rather than the empty String.
    pub is_null: bool,
    /// Original failure on error.
    pub failure: Failure,
}
/// Actual JSONArray/JSONObject operations on their original resident values.
#[repr(C)]
pub struct ValueOperations {
    /// Clones one original constructor/getter result reference.
    pub retain: unsafe extern "C" fn(*mut c_void),
    /// Releases that same API-owned reference; not an independent Android release API.
    pub release: unsafe extern "C" fn(*mut c_void),
    /// Original untyped JSONArray.get; an explicit cast remains at the consumer.
    pub array_get: unsafe extern "C" fn(*mut c_void, i32) -> ValueResult,
    /// Original JSONArray.length.
    pub array_length: unsafe extern "C" fn(*mut c_void) -> i32,
    /// Appends the same original value, without reparsing or a serialized copy.
    pub array_put: unsafe extern "C" fn(*mut c_void, ValueReference) -> Failure,
    /// Original JSONObject.getString coercion.
    pub object_string: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> TextResult,
    /// Original JSONObject.getBoolean coercion.
    pub object_boolean: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> IntegerResult,
    /// Original JSONObject.getInt coercion.
    pub object_integer: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> IntegerResult,
    /// Original JSONObject.getJSONArray type check and getter reference.
    pub object_array: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> ValueResult,
    /// Original compact JSONArray/JSONObject override, including its nullable result.
    pub to_string: unsafe extern "C" fn(*mut c_void) -> TextResult,
}
