// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/drawable/Drawable.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Drawable.setTintList over the existing canonical Drawable/color.
use super::*;
/// # Safety
/// Same live canonical Drawable, nullable retained ColorStateList handle and
/// original graphics owner throughout callback and failure RETURN.
// API: M:android.graphics.drawable.Drawable#setTintList(android.content.res.ColorStateList)
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_set_tint_list(
    value: *const Reference,
    tint: *const c_void,
    call_super: bool,
) -> *mut c_void {
    let result = (|| {
        let input = value
            .as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let drawable = receiver(input)?;
        let tint = std::ptr::NonNull::new(tint as *mut c_void).map(|handle| {
            native_color_state_list_client::ColorStateList::from_borrowed_handle(handle)
        });
        let owner = super::super::borrow_instance(handle(&drawable));
        if call_super { owner.set_tint_list_super(tint) } else { owner.set_tint_list(tint) }
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
