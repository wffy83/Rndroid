// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/graphics/java/android/graphics/drawable/TransitionDrawable.java
//   Copyright (C) 2008 The Android Open Source Project

//! Public TransitionDrawable controls on the original drawable owner.
use super::*;

/// # Safety
/// The Drawable and any output are live on the original serialized graphics caller.
// API: M:android.graphics.drawable.TransitionDrawable#startTransition(int), M:android.graphics.drawable.TransitionDrawable#resetTransition(), M:android.graphics.drawable.TransitionDrawable#reverseTransition(int), M:android.graphics.drawable.TransitionDrawable#setCrossFadeEnabled(boolean), M:android.graphics.drawable.TransitionDrawable#isCrossFadeEnabled()
#[no_mangle]
pub unsafe extern "C" fn native_transition_drawable_sdk_operation(
    source: *const Reference, operation: u32, value: i32, output: *mut bool,
) -> *mut c_void {
    let result = (|| {
        let drawable = receiver(source)?;
        let drawable = super::super::borrow_instance(handle(&drawable));
        match operation {
            0 => drawable.start_transition(value),
            1 => drawable.reset_transition(),
            2 => drawable.reverse_transition(value),
            3 => drawable.set_cross_fade_enabled(value != 0),
            4 => {
                output.write(drawable.is_cross_fade_enabled()?);
                Ok(())
            }
            _ => Err(native_throwable_sdk::illegal_argument_message(None)),
        }
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
