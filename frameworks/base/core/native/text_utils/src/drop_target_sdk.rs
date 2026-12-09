// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/TextUtils.java
// Copyright (C) 2006 The Android Open Source Project

//! Public TextUtils API projections over the existing text/measurement owners.
//! No APP line breaker, buffer, snapshot or ellipsis cache is introduced.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{TextLease, TruncateAt};
use std::ffi::c_void;

fn finish(result: Result<(), CallbackFailure>) -> *mut c_void {
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
unsafe fn text(input: Option<&Reference>) -> Result<Option<TextLease>, CallbackFailure> {
    input
        .map(|value| crate::native_spannable::sdk::acquire(value))
        .transpose()
}
/// Original TextUtils.equals, including reference identity and virtual read order.
/// # Safety
/// Paired canonical text references and writable output; keep each original
/// source through callbacks, returned CF and all foreign release RETURN.
// API: M:android.text.TextUtils#equals(CharSequence,CharSequence)
#[no_mangle]
pub unsafe extern "C" fn native_text_utils_sdk_equals(
    left: *const Reference,
    right: *const Reference,
    output: *mut bool,
) -> *mut c_void {
    let left = left.as_ref();
    let right = right.as_ref();
    let result = (|| {
        let left = text(left)?;
        let right = text(right)?;
        let equal = match (&left, &right) {
            (Some(left), Some(right)) => {
                let left_value = left.resident();
                let right_value = right.resident();
                if left_value.same_object(&right_value) { true } else {
                    crate::native_text_utils::equals(Some(&left_value), Some(&right_value))?
                }
            }
            (None, None) => true,
            _ => false,
        };
        output.write(equal);
        Ok(())
    })();
    finish(result)
}
/// Original four-argument ellipsize on the same canonical text and TextPaint.
/// # Safety
/// Paired actual objects and serialized original Paint owner; writable owned
/// result. No source/Paint field loan may span an original callback.
// API: M:android.text.TextUtils#ellipsize(CharSequence,android.text.TextPaint,float,android.text.TextUtils.TruncateAt)
#[no_mangle]
pub unsafe extern "C" fn native_text_utils_sdk_ellipsize(
    text_input: *const Reference,
    paint_input: *const Reference,
    width: f32,
    method: i32,
    method_present: bool,
    output: *mut Reference,
) -> *mut c_void {
    let original_text = text_input.as_ref();
    let original_paint = paint_input.as_ref();
    let result = (|| {
        let text = text(original_text)?;
        let paint = original_paint
            .map(|paint| crate::native_text_paint::sdk::acquire(paint))
            .transpose()?;
        let method = if !method_present {
            None
        } else {
            Some(match method {
                0 => TruncateAt::Start,
                1 => TruncateAt::Middle,
                2 => TruncateAt::End,
                3 => TruncateAt::Marquee,
                _ => return Err(native_throwable_sdk::illegal_argument_message(None)),
            })
        };
        let result = match &text {
            Some(text) => crate::native_text_utils::ellipsize(Some(text.resident()), paint, width, method, false, None)?,
            None => crate::native_text_utils::ellipsize(None, paint, width, method, false, None)?,
        };
        output.write(crate::native_spannable::sdk::reference(result));
        Ok(())
    })();
    finish(result)
}
