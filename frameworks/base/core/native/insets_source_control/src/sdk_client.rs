// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/InsetsSourceControl.java
// Copyright (C) 2018 The Android Open Source Project

//! Stateless same-Frame InsetsSourceControl API reader; no Point/control/leash owner copy.

#[cfg(not(native_framework_libcore))]
extern crate self as native_insets_source_control_sdk;

use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use native_surface_control_sdk::SurfaceControl;
use std::ffi::c_void;
#[derive(Clone)]
/// Same original issuing Frame control, not another leash or mutable Point owner.
pub struct InsetsSourceControl(SharedReference);
impl InsetsSourceControl {
    /// Retain an actual nonnull array element returned by its Frame producer.
    ///
    /// # Safety
    /// The value is the original Frame-issued control element.
    pub unsafe fn from_reference(value: &Reference) -> Self {
        Self(SharedReference::from_owned(value.clone()))
    }
    /// Original control-object identity, distinct from native surface identity.
    pub fn same_object(&self, other: &Self) -> bool { self.0.as_ptr() == other.0.as_ptr() }
    /// Read this control's original type field.
    pub fn source_type(&self) -> Result<i32, CallbackFailure> {
        let mut output = 0; complete(unsafe { native_insets_source_control_sdk_type(self.0.as_reference(), &mut output) })?; Ok(output)
    }
    /// Retain the same nullable SurfaceControl wrapper without copying a native leash.
    pub fn leash(&self) -> Result<Option<SurfaceControl>, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit(); let mut present = false;
        complete(unsafe { native_insets_source_control_sdk_leash(self.0.as_reference(), output.as_mut_ptr(), &mut present) })?;
        Ok(if present { Some(unsafe { SurfaceControl::from_owned_reference(output.assume_init()) }) } else { None })
    }
    /// Retain this control's same final, nullable mutable Point field.
    pub fn surface_position(&self) -> Result<Option<SurfacePosition>, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit(); let mut present = false;
        complete(unsafe { native_insets_source_control_sdk_position(self.0.as_reference(), output.as_mut_ptr(), &mut present) })?;
        Ok(if present { Some(SurfacePosition(unsafe { output.assume_init() })) } else { None })
    }
    /// Original actual consumer method reference SurfaceControl::release, not final control drop.
    pub fn release_leash(&self) -> Result<(), CallbackFailure> {
        complete(unsafe { native_insets_source_control_sdk_release_leash(self.0.as_reference()) })
    }
    /// Read the original nullable immutable Insets hint at this call.
    pub fn insets_hint(&self) -> Result<Option<[i32;4]>, CallbackFailure> {
        let mut output = [0;4]; let mut present = false;
        complete(unsafe { native_insets_source_control_sdk_hint(self.0.as_reference(), output.as_mut_ptr(), &mut present) })?;
        Ok(if present { Some(output) } else { None })
    }
}
/// The original final surface-position Point, retaining its live mutable fields.
#[derive(Clone)]
pub struct SurfacePosition(Reference);
impl SurfacePosition {
    /// Read the same original Point's x field at the reached consumer operation.
    pub fn x(&self) -> Result<i32, CallbackFailure> { self.field(true) }
    /// Read the same original Point's y field at the reached consumer operation.
    pub fn y(&self) -> Result<i32, CallbackFailure> { self.field(false) }
    fn field(&self, x: bool) -> Result<i32, CallbackFailure> {
        let mut output = 0; complete(unsafe { native_insets_source_control_sdk_position_field(&self.0, x, &mut output) })?; Ok(output)
    }
    /// Original Point identity/null/coordinate short-circuit comparison.
    pub fn equals(&self, old: Option<&Self>) -> Result<bool, CallbackFailure> {
        let mut output = false; complete(unsafe { native_insets_source_control_sdk_position_equals(&self.0,
            old.map_or(std::ptr::null(), |value| &value.0), &mut output) })?; Ok(output)
    }
}
fn complete(original: *mut c_void) -> Result<(), CallbackFailure> {
    if original.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(original) }) }
}
extern "C" {
    fn native_insets_source_control_sdk_type(value: *const Reference, output: *mut i32) -> *mut c_void;
    fn native_insets_source_control_sdk_leash(value: *const Reference, output: *mut Reference, present: *mut bool) -> *mut c_void;
    fn native_insets_source_control_sdk_position(value: *const Reference, output: *mut Reference, present: *mut bool) -> *mut c_void;
    fn native_insets_source_control_sdk_position_field(value: *const Reference, x: bool, output: *mut i32) -> *mut c_void;
    fn native_insets_source_control_sdk_position_equals(value: *const Reference, old: *const Reference, output: *mut bool) -> *mut c_void;
    fn native_insets_source_control_sdk_release_leash(value: *const Reference) -> *mut c_void;
    fn native_insets_source_control_sdk_hint(value: *const Reference, output: *mut i32, present: *mut bool) -> *mut c_void;
}
const _: native_surface_control_sdk::NullableSurfaceControlGetter = native_insets_source_control_sdk_leash;
