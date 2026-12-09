// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/drawable/Drawable.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless original nullable Drawable tint-list setter.
use super::*;
use native_color_state_list_client::ColorStateList;
impl Drawable {
    /// Applies or clears the tint through the receiver's actual virtual method.
    pub fn set_tint_list(&self, tint: Option<&ColorStateList>) -> Result<(), CallbackFailure> {
        self.apply_tint_list(tint, false)
    }

    /// Calls the declared Drawable superclass from an overriding tint setter.
    pub fn set_tint_list_super(&self, tint: Option<&ColorStateList>) -> Result<(), CallbackFailure> {
        self.apply_tint_list(tint, true)
    }

    fn apply_tint_list(&self, tint: Option<&ColorStateList>, call_super: bool) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_drawable_sdk_set_tint_list(
                value: *const Reference,
                tint: *const c_void,
                call_super: bool,
            ) -> *mut c_void;
        }
        unsafe {
            check(native_drawable_sdk_set_tint_list(
                self.as_reference(),
                tint.map_or(std::ptr::null(), ColorStateList::as_native_handle),
                call_super,
            ))
        }
    }
}
