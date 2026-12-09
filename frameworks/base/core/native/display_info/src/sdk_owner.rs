// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/DisplayInfo.java
// Copyright (C) 2012 The Android Open Source Project

//! Original DisplayInfo allocation, with field readers in this same owner.
use super::DisplayInfo;
#[path = "sdk_cutout_geometry.rs"] mod cutout_geometry;
use native_application_abi::Reference;
use native_display_info_sdk::{DisplayInfoReference, CutoutReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::{Arc, Mutex, MutexGuard}};

/// Original mutable object; copyFrom updates this allocation, not its SDK facade.
pub struct DisplayInfoObject(Mutex<DisplayInfo>);
impl DisplayInfoObject {
    /// Original no-argument constructor defaults, after the original field initializers.
    pub fn new() -> Arc<Self> { Arc::new(Self(Mutex::new(DisplayInfo::default()))) }
    /// Original copyFrom called even when Display.getDisplayInfo returns false.
    pub fn copy_from(&self, info: &DisplayInfo) { *fields(self) = info.clone(); }
    /// Adopt a constructor-issued same-owner object without inspecting APP layout.
    /// # Safety
    /// Reference is live throughout this synchronous validation and retention.
    pub unsafe fn from_borrowed_reference(reference: &Reference) -> Result<Arc<Self>, CallbackFailure> {
        if !reference.has_class(REFERENCE_CLASS.identity()) {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "DisplayInfo reference was not issued by its original constructor")));
        }
        Arc::increment_strong_count(reference.as_ptr().cast::<Self>());
        Ok(Arc::from_raw(reference.as_ptr().cast::<Self>()))
    }
    /// Same field view, owning exactly one reference to this DisplayInfo.
    pub fn sdk_reference(self: &Arc<Self>) -> DisplayInfoReference {
        DisplayInfoReference { object: unsafe { Reference::from_class_parts(Arc::into_raw(self.clone()).cast(), retain, release, REFERENCE_CLASS.identity()) },
            logical_width, logical_height, rotation, logical_density_dpi, kind, owner_uid,
            flags, cutout }
    }
}
fn fields(object: &DisplayInfoObject) -> MutexGuard<'_, DisplayInfo> {
    object.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
// API: C:android.view.DisplayInfo#<init>()
unsafe extern "C" fn retain(object: *const c_void) {
    Arc::increment_strong_count(object.cast::<DisplayInfoObject>());
}
// API: C:android.view.DisplayInfo#<init>()
unsafe extern "C" fn release(object: *const c_void) {
    drop(Arc::from_raw(object.cast::<DisplayInfoObject>()));
}
// API: F:android.view.DisplayInfo#logicalWidth
unsafe extern "C" fn logical_width(object: *const c_void) -> i32 { fields(&*object.cast::<DisplayInfoObject>()).logical_width }
// API: F:android.view.DisplayInfo#logicalHeight
unsafe extern "C" fn logical_height(object: *const c_void) -> i32 { fields(&*object.cast::<DisplayInfoObject>()).logical_height }
// API: F:android.view.DisplayInfo#rotation
unsafe extern "C" fn rotation(object: *const c_void) -> i32 { fields(&*object.cast::<DisplayInfoObject>()).rotation }
// API: F:android.view.DisplayInfo#logicalDensityDpi
unsafe extern "C" fn logical_density_dpi(object: *const c_void) -> i32 { fields(&*object.cast::<DisplayInfoObject>()).logical_density_dpi }
// API: F:android.view.DisplayInfo#type
unsafe extern "C" fn kind(object: *const c_void) -> i32 { fields(&*object.cast::<DisplayInfoObject>()).kind }
// API: F:android.view.DisplayInfo#ownerUid
unsafe extern "C" fn owner_uid(object: *const c_void) -> i32 { fields(&*object.cast::<DisplayInfoObject>()).owner_uid }
// API: F:android.view.DisplayInfo#flags
unsafe extern "C" fn flags(object: *const c_void) -> i32 { fields(&*object.cast::<DisplayInfoObject>()).flags }
// API: F:android.view.DisplayInfo#displayCutout
unsafe extern "C" fn cutout(object: *const c_void, output: *mut CutoutReference) -> bool {
    let value = fields(&*object.cast::<DisplayInfoObject>()).cutout.clone();
    let Some(value) = value else { return false; };
    output.write(cutout_reference(value));
    true
}

/// Reuse the same class and retained value for both Display and DisplayInfo readers.
pub fn cutout_reference(value: super::Cutout) -> CutoutReference {
    CutoutReference { object: unsafe { native_application_abi::SharedReference::from_owned(Reference::from_class_parts(Arc::into_raw(Arc::new(value.0)).cast(),
        retain_cutout, release_cutout, native_application_abi::ReferenceClass::DISPLAY_CUTOUT)) }, safe: [safe_left, safe_top, safe_right, safe_bottom],
        waterfall, bounds: cutout_geometry::bounds, equals: cutout_geometry::equals }
}
// API: F:android.view.DisplayInfo#displayCutout
unsafe extern "C" fn retain_cutout(value: *const c_void) { Arc::increment_strong_count(value.cast::<crate::native_display_geometry_value_client::DefaultCutout>()); }
// API: F:android.view.DisplayInfo#displayCutout
unsafe extern "C" fn release_cutout(value: *const c_void) { drop(Arc::from_raw(value.cast::<crate::native_display_geometry_value_client::DefaultCutout>())); }
// API: M:android.view.DisplayCutout#getSafeInsetLeft()
unsafe extern "C" fn safe_left(value: *const c_void) -> i32 { (*value.cast::<crate::native_display_geometry_value_client::DefaultCutout>()).safe_insets()[0] }
// API: M:android.view.DisplayCutout#getSafeInsetTop()
unsafe extern "C" fn safe_top(value: *const c_void) -> i32 { (*value.cast::<crate::native_display_geometry_value_client::DefaultCutout>()).safe_insets()[1] }
// API: M:android.view.DisplayCutout#getSafeInsetRight()
unsafe extern "C" fn safe_right(value: *const c_void) -> i32 { (*value.cast::<crate::native_display_geometry_value_client::DefaultCutout>()).safe_insets()[2] }
// API: M:android.view.DisplayCutout#getSafeInsetBottom()
unsafe extern "C" fn safe_bottom(value: *const c_void) -> i32 { (*value.cast::<crate::native_display_geometry_value_client::DefaultCutout>()).safe_insets()[3] }
// API: M:android.view.DisplayCutout#getWaterfallInsets()
unsafe extern "C" fn waterfall(value: *const c_void, out: *mut i32) {
    std::ptr::copy_nonoverlapping((*value.cast::<crate::native_display_geometry_value_client::DefaultCutout>()).waterfall_insets().as_ptr(), out, 4);
}
/// Original DisplayInfo constructor; result is an uninitialized same-version view.
/// # Safety
/// output is writable and remains live for this synchronous construction.
// API: C:android.view.DisplayInfo#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_display_info_sdk_new(output: *mut DisplayInfoReference) -> *mut c_void {
    if output.is_null() {
        return CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "DisplayInfo constructor result slot is absent")).into_owned_handle();
    }
    output.write(DisplayInfoObject::new().sdk_reference());
    std::ptr::null_mut()
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
