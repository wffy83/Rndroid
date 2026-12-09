// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/drawable/Drawable.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Drawable.setTint(int) delegates its SAME ColorStateList setter.
use super::*;
/// # Safety
/// Original canonical Drawable and serialized graphics/declaring owner.
// API: M:android.graphics.drawable.Drawable#setTint(int)
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_set_tint(value: *const Reference, color: u32) -> *mut c_void {
    let result = receiver(value).and_then(|drawable| {
        let tint = native_color_state_list_client::ColorStateList::value_of(color);
        super::super::borrow_instance(handle(&drawable)).set_tint_list(Some(tint))
    });
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// Original canonical Drawable and its serialized graphics/declaring owner.
// API: M:android.graphics.drawable.Drawable#setTintMode(android.graphics.PorterDuff.Mode), M:android.graphics.drawable.Drawable#setTintBlendMode(android.graphics.BlendMode)
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_set_tint_mode(
    value: *const Reference, present: bool, mode: i32, legacy: bool, call_super: bool,
) -> *mut c_void {
    let result = receiver(value).and_then(|drawable| {
        let max = if legacy { 17 } else { 28 };
        if present && !(0..=max).contains(&mode) {
            return Err(native_throwable_sdk::illegal_argument_message(None));
        }
        let mode = present.then_some(mode);
        let owner = super::super::borrow_instance(handle(&drawable));
        if legacy { owner.set_tint_mode(mode, call_super) }
        else { owner.apply_tint_blend_mode(mode, call_super) }
    });
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
