// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/InsetsState.java
// Copyright (C) 2018 The Android Open Source Project

//! Stateless SDK for the allocating Framework InsetsState and its final Rect field.
#![deny(missing_docs)]
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// One original mutable state; no sources or geometry are copied into the APP.
#[derive(Clone)]
pub struct InsetsState(SharedReference);
/// The original state's final mDisplayFrame Rect projection. Retaining it keeps
/// its allocating state alive; values are read only by the actual calculate call.
#[derive(Clone)]
pub struct DisplayFrame(Reference);
impl InsetsState {
    /// Same allocating-owner state loan returned by its original Binder callback.
    /// The caller does not cast or copy its source/Rect payload.
    ///
    /// # Safety
    /// The loan comes from the same allocating InsetsState owner.
    pub unsafe fn from_borrowed_reference(reference: &Reference) -> Self {
        Self(SharedReference::from_owned(reference.clone()))
    }
    /// Original new InsetsState() at the reached field/record initialization.
    pub fn new() -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        complete(unsafe { native_insets_state_sdk_new(output.as_mut_ptr()) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }
    /// The original final mDisplayFrame, not an early by-value Rect copy.
    pub fn display_frame(&self) -> Result<DisplayFrame, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        complete(unsafe { native_insets_state_sdk_display_frame(self.as_reference(), output.as_mut_ptr()) })?;
        Ok(DisplayFrame(unsafe { output.assume_init() }))
    }
    /// Original calculateInsets(frame, types, ignoreVisibility). The frame's current
    /// fields and this same state's actual sources are read by their allocating owner.
    pub fn calculate_insets(&self, frame: Option<&DisplayFrame>, types: i32, ignore_visibility: bool)
        -> Result<[i32; 4], CallbackFailure> {
        let mut output = [0; 4];
        complete(unsafe { native_insets_state_sdk_calculate_insets(self.as_reference(),
            frame.map_or(std::ptr::null(), |value| &value.0), types, ignore_visibility,
            output.as_mut_ptr()) })?;
        Ok(output)
    }
    /// Same state identity for other original reached operations, never its layout.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }

    /// Original value comparison reads both actual owners at this reached call.
    pub fn equals(&self, other: Option<&Self>) -> Result<bool, CallbackFailure> {
        let mut output = false;
        complete(unsafe { native_insets_state_sdk_equals(self.as_reference(), other.map_or(std::ptr::null(), |value| value.as_reference()), &mut output) })?;
        Ok(output)
    }
    /// Original set(other, copySources); a true copy calls the actual source copy owner.
    pub fn set(&self, other: Option<&Self>, copy_sources: bool) -> Result<(), CallbackFailure> {
        complete(unsafe { native_insets_state_sdk_set(self.as_reference(), other.map_or(std::ptr::null(), |value| value.as_reference()), copy_sources) })
    }
    /// Same nullable source allocation; no source/frame snapshot is made here.
    pub fn peek_source(&self, id: i32) -> Result<Option<native_insets_source_sdk::InsetsSource>, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit(); let mut present = false;
        complete(unsafe { native_insets_state_sdk_peek_source(self.as_reference(), id, output.as_mut_ptr(), &mut present) })?;
        Ok(if present { Some(native_insets_source_sdk::InsetsSource::from_reference(&unsafe { output.assume_init() })) } else { None })
    }
    /// Source/default visibility from the original actual map, without source creation.
    pub fn is_source_or_default_visible(&self, id: i32, types: i32) -> Result<bool, CallbackFailure> {
        let mut output = false; complete(unsafe { native_insets_state_sdk_source_or_default_visible(self.as_reference(), id, types, &mut output) })?; Ok(output)
    }
    /// Original absent-source no-op; it does not manufacture an IME source.
    pub fn set_source_visible(&self, id: i32, visible: bool) -> Result<(), CallbackFailure> {
        complete(unsafe { native_insets_state_sdk_set_source_visible(self.as_reference(), id, visible) })
    }
}
fn complete(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
extern "C" {
    fn native_insets_state_sdk_equals(state: *const Reference, other: *const Reference, output: *mut bool) -> *mut c_void;
    fn native_insets_state_sdk_set(state: *const Reference, other: *const Reference, copy_sources: bool) -> *mut c_void;
    fn native_insets_state_sdk_peek_source(state: *const Reference, id: i32, output: *mut Reference, present: *mut bool) -> *mut c_void;
    fn native_insets_state_sdk_source_or_default_visible(state: *const Reference, id: i32, types: i32, output: *mut bool) -> *mut c_void;
    fn native_insets_state_sdk_set_source_visible(state: *const Reference, id: i32, visible: bool) -> *mut c_void;
    fn native_insets_state_sdk_new(output: *mut SharedReference) -> *mut c_void;
    fn native_insets_state_sdk_display_frame(state: *const Reference, output: *mut Reference) -> *mut c_void;
    fn native_insets_state_sdk_calculate_insets(state: *const Reference, frame: *const Reference,
        types: i32, ignore_visibility: bool, output: *mut i32) -> *mut c_void;
}
