// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/View.java
//   Copyright (C) 2006 The Android Open Source Project

//! Public View fading-edge operations on the original View owner.
use super::{result, View};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};

extern "C" {
    fn native_view_sdk_set_fading_edge_enabled(
        view: *const Reference,
        horizontal: bool,
        enabled: bool,
    ) -> *mut c_void;
    fn native_view_sdk_fading_edge_enabled(
        view: *const Reference,
        horizontal: bool,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_view_sdk_fading_edge_length(
        view: *const Reference,
        horizontal: bool,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_view_sdk_set_fading_edge_length(view: *const Reference, length: i32) -> *mut c_void;
}

impl View<'_> {
    /// Enables or disables fading at the left and right edges.
    pub fn set_horizontal_fading_edge_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        self.set_fading_edge_enabled(true, enabled)
    }

    /// Enables or disables fading at the top and bottom edges.
    pub fn set_vertical_fading_edge_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        self.set_fading_edge_enabled(false, enabled)
    }

    /// Returns whether horizontal fading is enabled.
    pub fn is_horizontal_fading_edge_enabled(&self) -> Result<bool, CallbackFailure> {
        self.fading_edge_enabled(true)
    }

    /// Returns whether vertical fading is enabled.
    pub fn is_vertical_fading_edge_enabled(&self) -> Result<bool, CallbackFailure> {
        self.fading_edge_enabled(false)
    }

    /// Returns the horizontal fade length in pixels, or zero when disabled.
    pub fn horizontal_fading_edge_length(&self) -> Result<i32, CallbackFailure> {
        self.fading_edge_length(true)
    }

    /// Returns the vertical fade length in pixels, or zero when disabled.
    pub fn vertical_fading_edge_length(&self) -> Result<i32, CallbackFailure> {
        self.fading_edge_length(false)
    }

    /// Sets the shared fade length in pixels without changing either flag.
    pub fn set_fading_edge_length(&self, length: i32) -> Result<(), CallbackFailure> {
        unsafe {
            result(native_view_sdk_set_fading_edge_length(
                self.as_reference(),
                length,
            ))
        }
    }

    fn set_fading_edge_enabled(
        &self,
        horizontal: bool,
        enabled: bool,
    ) -> Result<(), CallbackFailure> {
        unsafe {
            result(native_view_sdk_set_fading_edge_enabled(
                self.as_reference(),
                horizontal,
                enabled,
            ))
        }
    }

    fn fading_edge_enabled(&self, horizontal: bool) -> Result<bool, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            result(native_view_sdk_fading_edge_enabled(
                self.as_reference(),
                horizontal,
                output.as_mut_ptr(),
            ))?;
            Ok(output.assume_init())
        }
    }

    fn fading_edge_length(&self, horizontal: bool) -> Result<i32, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            result(native_view_sdk_fading_edge_length(
                self.as_reference(),
                horizontal,
                output.as_mut_ptr(),
            ))?;
            Ok(output.assume_init())
        }
    }
}
