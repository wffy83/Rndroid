// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/slice/SliceProvider.java
// Copyright (C) 2017 The Android Open Source Project

//! Pure SDK reference to the original Framework SliceProvider derived allocation.
use native_application_abi::Reference;
/// Same immutable caller varargs array, retained rather than copied into another owner.
#[repr(C)]
pub struct PermissionsReference {
    /// One lease of the original array and all UTF-16 String backing storage.
    pub object: Reference,
    /// Borrowed nullable String spans while object remains live.
    pub values: *const native_uri_abi::Text,
    /// Original array length, including null String entries.
    pub length: usize,
}
impl Clone for PermissionsReference {
    fn clone(&self) -> Self {
        Self { object: self.object.clone(), values: self.values, length: self.length }
    }
}
// The selected original varargs array is private/immutable; its issuer uses atomic leases.
unsafe impl Send for PermissionsReference {}
unsafe impl Sync for PermissionsReference {}
/// Its superclass receipt is borrowed for exactly the lifetime of the same retained object.
#[repr(C)]
pub struct SliceProviderReference {
    /// One owned reference issued by the original Frame SliceProvider allocator.
    pub object: Reference,
    /// Same ContentProvider superclass; this field adds no separate owned base lease.
    pub superclass: native_content_provider_abi::Reference,
}

/// Synchronous subclass part of the original SliceProvider.call. Uri and Parcelable
/// values are the original Framework loans, readable only during the invocation.
#[repr(C)]
pub struct SliceCallbackRequest {
    /// Class method selected by the platform SliceProvider.
    pub operation: u32,
    /// Normalized Uri after the original ContentProvider checks, or null.
    pub uri: *const native_uri_abi::UriReference,
    /// Original Bundle ArrayList of SliceSpecs, borrowed through onBindSlice.
    pub specs: *const std::ffi::c_void,
    /// Verified original calling package for the permission request.
    pub package: native_uri_abi::Text,
}

/// The original authorized onBindSlice call.
pub const ON_BIND: u32 = 1;
/// The system's onSlicePinned callback.
pub const ON_PINNED: u32 = 2;
/// The system's onSliceUnpinned callback.
pub const ON_UNPINNED: u32 = 3;
/// The permission Slice generated after the original authorization denial.
pub const ON_PERMISSION: u32 = 4;
/// The original onGetSliceDescendants query.
pub const ON_DESCENDANTS: u32 = 5;

/// Virtual subclass implementation runs synchronously on the calling Provider thread.
pub type SliceCallback = unsafe extern "C" fn(*mut std::ffi::c_void, *const SliceCallbackRequest,
    *mut std::ffi::c_void, native_content_provider_image_abi::CallReceiver) -> *mut std::ffi::c_void;
