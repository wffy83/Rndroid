// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/TextUtils.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless original TextUtils public API; all algorithms stay in Framework.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_spannable_client::CharSequence;
use native_text_paint_client::TextPaint;
use std::{ffi::c_void, mem::MaybeUninit};
/// Public original truncation constants in their original declaration order.
#[derive(Clone, Copy)]
#[repr(i32)]
pub enum TruncateAt {
    /// Original START.
    Start = 0,
    /// Original MIDDLE.
    Middle = 1,
    /// Original END.
    End = 2,
    /// Original MARQUEE.
    Marquee = 3,
}
/// Original identity/null/length/CharAt comparison, without a text snapshot.
pub fn equals(
    left: Option<&CharSequence>,
    right: Option<&CharSequence>,
) -> Result<bool, CallbackFailure> {
    extern "C" {
        fn native_text_utils_sdk_equals(
            left: *const Reference,
            right: *const Reference,
            output: *mut bool,
        ) -> *mut c_void;
    }
    let mut output = false;
    unsafe {
        check(native_text_utils_sdk_equals(
            left.map_or(std::ptr::null(), |v| v.as_reference() as *const Reference),
            right.map_or(std::ptr::null(), |v| v.as_reference() as *const Reference),
            &mut output,
        ))?;
    }
    Ok(output)
}
/// Original four-argument TextUtils.ellipsize returning the actual result object.
pub fn ellipsize(
    text: Option<&CharSequence>,
    paint: Option<&TextPaint>,
    width: f32,
    method: Option<TruncateAt>,
) -> Result<CharSequence, CallbackFailure> {
    extern "C" {
        fn native_text_utils_sdk_ellipsize(
            text: *const Reference,
            paint: *const Reference,
            width: f32,
            method: i32,
            present: bool,
            output: *mut Reference,
        ) -> *mut c_void;
    }
    let mut output = MaybeUninit::uninit();
    unsafe {
        check(native_text_utils_sdk_ellipsize(
            text.map_or(std::ptr::null(), |v| v.as_reference() as *const Reference),
            paint.map_or(std::ptr::null(), |v| v.as_reference() as *const Reference),
            width,
            method.map_or(0, |v| v as i32),
            method.is_some(),
            output.as_mut_ptr(),
        ))?;
        Ok(CharSequence::from_reference(output.assume_init()))
    }
}
unsafe fn check(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() {
        Ok(())
    } else {
        Err(CallbackFailure::from_owned_handle(failure))
    }
}
