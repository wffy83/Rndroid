// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/InsetsSource.java
// Copyright (C) 2018 The Android Open Source Project

//! Stateless API views of the same Frame InsetsSource and its final mFrame Rect.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
#[derive(Clone)]
/// Same issuing Frame source, retaining its mutable fields rather than a DTO.
pub struct InsetsSource(Reference);
#[derive(Clone)]
/// Same source's final mutable mFrame Rect, sampled only when its fields are read.
pub struct Frame(Reference);
impl InsetsSource {
    /// Retain an original peekSource argument/result without copying its fields.
    pub fn from_reference(value: &Reference) -> Self { Self(value.clone()) }
    /// Read the same source's actual visible field.
    pub fn is_visible(&self) -> Result<bool, CallbackFailure> {
        let mut value = false; complete(unsafe { native_insets_source_sdk_visible(&self.0, &mut value) })?; Ok(value)
    }
    /// Retain the original final Rect field, not its current coordinate values.
    pub fn frame(&self) -> Result<Frame, CallbackFailure> {
        let mut value = std::mem::MaybeUninit::uninit();
        complete(unsafe { native_insets_source_sdk_frame(&self.0, value.as_mut_ptr()) })?;
        Ok(Frame(unsafe { value.assume_init() }))
    }
}
impl Frame {
    /// Retaining a Rect does not copy it. Values are sampled at the reached read,
    /// after any intervening source/state operations.
    pub fn values(&self) -> Result<[i32;4], CallbackFailure> {
        let mut output = [0;4]; complete(unsafe { native_insets_source_sdk_frame_values(&self.0, output.as_mut_ptr()) })?; Ok(output)
    }
    /// Original Rect coordinate comparison at the actual equals call.
    pub fn equals(&self, other: &Self) -> Result<bool, CallbackFailure> {
        Ok(self.0.as_ptr() == other.0.as_ptr() || self.values()? == other.values()?)
    }
}
fn complete(original: *mut c_void) -> Result<(), CallbackFailure> {
    if original.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(original) }) }
}
extern "C" {
    fn native_insets_source_sdk_visible(value: *const Reference, output: *mut bool) -> *mut c_void;
    fn native_insets_source_sdk_frame(value: *const Reference, output: *mut Reference) -> *mut c_void;
    fn native_insets_source_sdk_frame_values(value: *const Reference, output: *mut i32) -> *mut c_void;
}
