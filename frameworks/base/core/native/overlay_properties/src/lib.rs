// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/hardware/OverlayProperties.java
// Copyright (C) 2022 The Android Open Source Project

//! OverlayProperties ownership and Parcel operations over the original gui C++ value.

#[cfg(not(native_framework_libcore))]
extern crate self as native_overlay_properties;

use binder::binder_impl::BorrowedParcel;
use binder::unstable_api::{AParcel, AsNative};
use std::ffi::c_void;

extern "C" {
    fn native_overlay_properties_release(value: *mut c_void);
    fn native_overlay_properties_support_fp16(value: *const c_void) -> bool;
    fn native_overlay_properties_support_mixed(value: *const c_void) -> bool;
    fn native_overlay_properties_read(parcel: *const AParcel, present: *mut bool) -> *mut c_void;
    fn native_overlay_properties_write(value: *const c_void, parcel: *mut AParcel) -> i32;
}

/// Owns one gui::OverlayProperties allocation, or the original released/null-native-object state.
/// This is not a cached pair of capabilities and does not own a display authority.
#[derive(Debug)]
pub struct OverlayProperties { value: *mut c_void }

// Read operations only inspect the immutable gui value. Release requires an exclusive borrow.
unsafe impl Send for OverlayProperties {}
unsafe impl Sync for OverlayProperties {}

impl OverlayProperties {
    /// Transfers one allocation from the original Native producer; null is a valid released state.
    ///
    /// # Safety
    /// Non-null value must be a uniquely owned `new android::gui::OverlayProperties` allocation.
    /// No other owner may delete or mutate it after transfer.
    pub unsafe fn from_native(value: *mut c_void) -> Self { Self { value } }

    /// Tests all required FP16/BT2020/ST2084/full-range entries in the same buffer combination.
    pub fn support_fp16_for_hdr(&self) -> bool {
        // SAFETY: Self retains the allocation, including its supported null-native state.
        unsafe { native_overlay_properties_support_fp16(self.value) }
    }

    /// Returns the original HWC mixed-color-space capability, or false after release.
    pub fn support_mixed_color_spaces(&self) -> bool {
        // SAFETY: Shared read cannot overlap this object's exclusive release.
        unsafe { native_overlay_properties_support_mixed(self.value) }
    }

    /// Releases the local reference once; subsequent release calls are no-ops.
    pub fn release(&mut self) {
        let value = std::mem::replace(&mut self.value, std::ptr::null_mut());
        // SAFETY: This is the unique owner; delete nullptr is also valid.
        unsafe { native_overlay_properties_release(value) };
    }

    /// Reads the original inner presence marker and native payload. A zero marker is None;
    /// a nonzero marker with an invalid native payload is Some(released), as in CREATOR.
    /// This does not consume an enclosing AIDL typed-object presence marker.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Option<Self> {
        let mut present = false;
        // SAFETY: Binder lends a live AParcel; C++ consumes it synchronously and transfers ownership.
        let value = unsafe { native_overlay_properties_read(parcel.as_native(), &mut present) };
        if present { Some(Self { value }) } else { None }
    }

    /// Writes the original inner presence marker and payload, retaining this local reference.
    /// Returns the original native status from the marker write, without changing payload errors.
    /// An enclosing AIDL typed-object presence marker belongs to the caller.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> i32 {
        // SAFETY: Both the value and exclusively borrowed destination stay live synchronously.
        unsafe { native_overlay_properties_write(self.value, parcel.as_native_mut()) }
    }
}

impl Drop for OverlayProperties {
    fn drop(&mut self) { self.release(); }
}
