// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/drawable/Drawable.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Drawable tint color and blending mode on the same receiver.
use crate::{check, Drawable};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
impl Drawable {
    /// # Safety
    /// Same actual serialized Drawable/weak callback source through RETURN.
    pub unsafe fn set_tint(&self, color: u32) -> Result<(), CallbackFailure> {
        extern "C" { fn native_drawable_sdk_set_tint(value: *const Reference, color: u32) -> *mut c_void; }
        let failure = native_drawable_sdk_set_tint(self.as_reference(), color);
        if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
    }

    /// Sets the original nullable BlendMode through the Drawable's virtual method.
    pub fn set_tint_blend_mode(&self, mode: Option<i32>) -> Result<(), CallbackFailure> {
        self.apply_tint_mode(mode, false, false)
    }

    /// Calls the inherited BlendMode setter from a declaring override.
    pub fn set_tint_blend_mode_super(&self, mode: Option<i32>) -> Result<(), CallbackFailure> {
        self.apply_tint_mode(mode, false, true)
    }

    /// Sets the nullable PorterDuff.Mode through the Drawable's legacy virtual method.
    pub fn set_tint_mode(&self, mode: Option<i32>) -> Result<(), CallbackFailure> {
        self.apply_tint_mode(mode, true, false)
    }

    /// Calls the inherited legacy tint-mode setter from a declaring override.
    pub fn set_tint_mode_super(&self, mode: Option<i32>) -> Result<(), CallbackFailure> {
        self.apply_tint_mode(mode, true, true)
    }

    fn apply_tint_mode(&self, mode: Option<i32>, legacy: bool, call_super: bool) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_drawable_sdk_set_tint_mode(
                value: *const Reference, present: bool, mode: i32, legacy: bool, call_super: bool,
            ) -> *mut c_void;
        }
        unsafe {
            check(native_drawable_sdk_set_tint_mode(
                self.as_reference(), mode.is_some(), mode.unwrap_or_default(), legacy, call_super,
            ))
        }
    }
}
