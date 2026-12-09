// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Immutable Country parcel fields and the original CountryListener API callback.
use native_application_abi::SharedReference;
use std::ffi::c_void;

/// Borrowed nullable Country value; UTF-16 storage belongs to the synchronous caller.
#[repr(C)]
pub struct CountryView {
    /// Original nullable Parcelable presence, not an empty country code.
    pub present: bool,
    /// Original immutable normalized ISO String.
    pub iso: *const u16,
    /// Number of UTF-16 code units.
    pub length: usize,
    /// Original COUNTRY_SOURCE_* value.
    pub source: i32,
    /// Original elapsed-realtime timestamp read from the same Parcel.
    pub timestamp: i64,
}
/// The same original CountryListener identity and its concrete callback.
#[repr(C)]
#[derive(Clone)]
pub struct Listener {
    /// One retained reference to the actual listener allocation.
    pub object: SharedReference,
    /// Synchronous original onCountryDetected; null transfers success, otherwise same CF.
    pub detected: unsafe extern "C" fn(*const c_void, *const CountryView) -> *mut c_void,
}
