// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/DisplayInfo.java
// Copyright (C) 2012 The Android Open Source Project

//! Stateless field references to the original mutable DisplayInfo in Framework.
#![deny(missing_docs)]
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// Same-version field view; the object reference owns the allocating DisplayInfo.
#[repr(C)]
#[derive(Clone)]
pub struct DisplayInfoReference {
    /// Original object, retained using its allocating operations.
    pub object: Reference,
    /// Original logicalWidth field read.
    pub logical_width: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original logicalHeight field read.
    pub logical_height: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original rotation field read.
    pub rotation: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original logicalDensityDpi field read.
    pub logical_density_dpi: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original type field read.
    pub kind: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original ownerUid field read.
    pub owner_uid: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original flags field read.
    pub flags: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original nullable cutout; false leaves output uninitialized.
    pub cutout: unsafe extern "C" fn(*const c_void, *mut CutoutReference) -> bool,
}
/// Immutable geometry field view. Its object and fields stay in their allocating
/// Framework owner; this pure SDK carries no geometry engine or state.
#[repr(C)]
#[derive(Clone)]
pub struct CutoutReference {
    /// Original immutable object lease.
    pub object: SharedReference,
    /// Original four safe-inset getters in left/top/right/bottom order.
    pub safe: [unsafe extern "C" fn(*const c_void) -> i32; 4],
    /// Original getWaterfallInsets value projection.
    pub waterfall: unsafe extern "C" fn(*const c_void, *mut i32),
    /// Same original bounding values, including empty entries, in L/T/R/B order.
    pub bounds: unsafe extern "C" fn(*const c_void, *mut [i32; 4]),
    /// Original equals on another same-class immutable value.
    pub equals: unsafe extern "C" fn(*const c_void, *const Reference) -> bool,
}
impl CutoutReference {
    /// Original getBoundingRectTop returns a copy of the top entry, including an empty rect.
    pub fn bounding_rect_top(&self) -> [i32; 4] {
        let mut bounds = [[0; 4]; 4];
        unsafe { (self.bounds)(self.object.as_ptr(), bounds.as_mut_ptr()); }
        bounds[1]
    }
    /// Original getBoundingRects omits empty rectangles and copies each value.
    pub fn bounding_rectangles(&self) -> Vec<[i32; 4]> {
        let mut bounds = [[0; 4]; 4];
        unsafe { (self.bounds)(self.object.as_ptr(), bounds.as_mut_ptr()); }
        bounds.into_iter().filter(|rect| rect[0] < rect[2] && rect[1] < rect[3]).collect()
    }
    /// Original DisplayCutout.equals compares all fields, including parser info.
    pub fn value_equals(&self, other: &Self) -> bool {
        unsafe { (self.equals)(self.object.as_ptr(), other.object.as_reference()) }
    }
    /// Selected original safe-inset getter, not a copied geometry value.
    pub fn safe_inset(&self, side: usize) -> i32 { unsafe { (self.safe[side])(self.object.as_ptr()) } }
    /// Original waterfall Insets, read synchronously from the immutable owner.
    pub fn waterfall_insets(&self) -> [i32; 4] {
        let mut value = [0; 4];
        unsafe { (self.waterfall)(self.object.as_ptr(), value.as_mut_ptr()) };
        value
    }
}
/// Public SDK object. Its mutable fields/cache never live in the APP.
#[derive(Clone)]
pub struct DisplayInfo(DisplayInfoReference);
impl DisplayInfo {
    /// Original new DisplayInfo() at the caller's actual constructor point.
    pub fn new() -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_display_info_sdk_new(output.as_mut_ptr()) };
        if failure.is_null() { Ok(Self(unsafe { output.assume_init() })) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Borrowed constructor-issued reference, without copying fields.
    pub fn as_reference(&self) -> &Reference { &self.0.object }
    /// Original logicalWidth.
    pub fn logical_width(&self) -> i32 { unsafe { (self.0.logical_width)(self.0.object.as_ptr()) } }
    /// Original logicalHeight.
    pub fn logical_height(&self) -> i32 { unsafe { (self.0.logical_height)(self.0.object.as_ptr()) } }
    /// Original rotation.
    pub fn rotation(&self) -> i32 { unsafe { (self.0.rotation)(self.0.object.as_ptr()) } }
    /// Original logicalDensityDpi.
    pub fn logical_density_dpi(&self) -> i32 { unsafe { (self.0.logical_density_dpi)(self.0.object.as_ptr()) } }
    /// Original type.
    pub fn kind(&self) -> i32 { unsafe { (self.0.kind)(self.0.object.as_ptr()) } }
    /// Original ownerUid.
    pub fn owner_uid(&self) -> i32 { unsafe { (self.0.owner_uid)(self.0.object.as_ptr()) } }
    /// Original flags.
    pub fn flags(&self) -> i32 { unsafe { (self.0.flags)(self.0.object.as_ptr()) } }
    /// Retains the same nullable immutable field; no synthetic zero safe insets.
    pub fn cutout(&self) -> Option<CutoutReference> {
        let mut output = std::mem::MaybeUninit::uninit();
        unsafe { (self.0.cutout)(self.0.object.as_ptr(), output.as_mut_ptr()) }
            .then(|| unsafe { output.assume_init() })
    }
}
extern "C" {
    fn native_display_info_sdk_new(output: *mut DisplayInfoReference) -> *mut c_void;
}
