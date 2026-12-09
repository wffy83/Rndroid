// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/InsetsSource.java
// Copyright (C) 2018 The Android Open Source Project

//! Narrow process-shared InsetsSource ID creation for DisplayFrames' four class fields.

#[cfg(not(native_framework_libcore))]
extern crate self as native_insets_source_client;
#[cfg(not(native_framework_libcore))]
extern crate native_insets_source;

use std::ffi::c_void;
use std::ptr::NonNull;

use crate::native_insets_source::native_insets_source_copy;
use crate::native_insets_source::native_insets_source_create_display_cutout_id;
use crate::native_insets_source::native_insets_source_equals;
use crate::native_insets_source::native_insets_source_new_display_cutout;
use crate::native_insets_source::native_insets_source_new_ime;
use crate::native_insets_source::native_insets_source_set_frame;
use crate::native_insets_source::native_insets_source_type;
use crate::native_insets_source::native_insets_source_calculate_insets;
#[cfg(native_framework_libcore)]
use crate::native_insets_source::native_insets_source_retain;
#[cfg(native_framework_libcore)]
use crate::native_insets_source::native_insets_source_release;
extern "C" {
    #[cfg(not(native_framework_libcore))]
    fn native_insets_source_retain(source: *const c_void);
    #[cfg(not(native_framework_libcore))]
    fn native_insets_source_release(source: *const c_void);
}

/// The original `IllegalArgumentException` for an InsetsSource index outside [0, 2047].
#[derive(Debug)]
pub struct InvalidIndex;

impl std::fmt::Display for InvalidIndex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("IllegalArgumentException: InsetsSource index outside [0, 2047]")
    }
}
impl std::error::Error for InvalidIndex {}

/// Performs the original null-owner/display-cutout `InsetsSource.createId` call.
pub fn create_display_cutout_id(index: i32) -> Result<i32, InvalidIndex> {
    let mut id = 0;
    if unsafe { native_insets_source_create_display_cutout_id(index, &mut id) } == 0 {
        Ok(id)
    } else {
        Err(InvalidIndex)
    }
}

/// Original createId(null, 0, ime()): null identity is zero and IME type index is 3.
pub const ID_IME: i32 = 3;

/// One original shared-owner InsetsSource instance.
pub struct InsetsSource(NonNull<c_void>);

// The owner's mutable Rect lives behind its own monitor. DisplayFrames still
// performs operations under the enclosing ATMS/WMS global lock.
unsafe impl Send for InsetsSource {}
unsafe impl Sync for InsetsSource {}

impl InsetsSource {
    /// Original general constructor; no second allocation or copied source state.
    pub fn new(id: i32, kind: i32) -> Self {
        Self(NonNull::new(crate::native_insets_source::source_new(id, kind).cast_mut())
            .expect("InsetsSource allocation"))
    }
    /// Original Parcel constructor in the same class allocator, not a new C boundary.
    pub fn read_from_parcel(parcel: &binder::binder_impl::BorrowedParcel<'_>) -> Self {
        let value = crate::native_insets_source::source_read_from_parcel(parcel).cast_mut();
        Self(NonNull::new(value).expect("InsetsSource Parcel allocation"))
    }

    /// Original Parcelable on this retained source with the same owned failure lease.
    pub fn write_to_parcel(&self, parcel: &mut binder::binder_impl::BorrowedParcel<'_>, flags: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        unsafe { crate::native_insets_source::source_write_to_parcel(self.0.as_ptr(), parcel, flags) }
    }
    /// Borrows this allocation for a same-platform original-owner Rust call.
    /// The handle neither transfers nor retains a reference; this value must
    /// remain live through that synchronous call. APP clients do not interpret it.
    pub fn as_handle(&self) -> *const c_void { self.0.as_ptr().cast_const() }

    /// Original copy constructor, unlike Clone which retains the same Java object.
    pub fn copy(&self) -> Self {
        let value = unsafe { native_insets_source_copy(self.0.as_ptr()) }.cast_mut();
        Self(NonNull::new(value).expect("InsetsSource copy allocation"))
    }

    /// Original value comparison, including visible-frame nullness and flags.
    pub fn equals(&self, other: &Self) -> bool {
        unsafe { native_insets_source_equals(self.0.as_ptr(), other.0.as_ptr()) }
    }

    /// Runs `new InsetsSource(id, WindowInsets.Type.displayCutout())`.
    pub fn new_display_cutout(id: i32) -> Self {
        let value = native_insets_source_new_display_cutout(id).cast_mut();
        Self(NonNull::new(value).expect("InsetsSource allocation"))
    }

    /// Runs `new InsetsSource(id, WindowInsets.Type.ime())` at the same shared owner.
    pub fn new_ime(id: i32) -> Self {
        let value = native_insets_source_new_ime(id).cast_mut();
        Self(NonNull::new(value).expect("InsetsSource allocation"))
    }

    /// Mutates this source's original mFrame Rect.
    pub fn set_frame(&self, left: i32, top: i32, right: i32, bottom: i32) {
        unsafe { native_insets_source_set_frame(self.0.as_ptr(), left, top, right, bottom) }
    }

    /// Reads the original InsetsSource frame while retaining this source.
    #[cfg(native_framework_libcore)]
    pub fn frame(&self) -> [i32; 4] {
        unsafe { crate::native_insets_source::source_frame(self.as_handle()) }
    }

    /// Original source type retained by the shared owner, not reconstructed from its ID.
    pub fn source_type(&self) -> i32 {
        unsafe { native_insets_source_type(self.0.as_ptr()) }
    }

    /// InsetsSource.calculateInsets on the same mutable source; result is left/top/right/bottom.
    pub fn calculate_insets(&self, frame: [i32; 4], ignore_visibility: bool) -> [i32; 4] {
        let mut result = [0; 4];
        unsafe { native_insets_source_calculate_insets(self.0.as_ptr(), frame[0], frame[1],
            frame[2], frame[3], ignore_visibility, result.as_mut_ptr()) };
        result
    }
}

impl Clone for InsetsSource {
    fn clone(&self) -> Self {
        unsafe { native_insets_source_retain(self.0.as_ptr()) };
        Self(self.0)
    }
}

impl Drop for InsetsSource {
    fn drop(&mut self) { unsafe { native_insets_source_release(self.0.as_ptr()) } }
}
