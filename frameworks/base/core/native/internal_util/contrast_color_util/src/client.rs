// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Client for the shared Framework ContrastColorUtil.
use native_handler_runtime::CallbackFailure;

/// Computes the original contrast ratio between two packed ARGB colors.
pub fn calculate_contrast(foreground: i32, background: i32) -> Result<f64, CallbackFailure> {
    extern "C" {
        fn native_contrast_color_util_sdk_calculate_contrast(
            foreground: i32, background: i32, output: *mut f64,
        ) -> *mut std::ffi::c_void;
    }
    let mut output = 0.;
    let failure = unsafe {
        native_contrast_color_util_sdk_calculate_contrast(foreground, background, &mut output)
    };
    if failure.is_null() { Ok(output) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}

/// Original ContrastColorUtil.isColorLight(int).
pub fn is_color_light(color: i32) -> bool {
    extern "C" {
        fn native_contrast_color_util_sdk_is_color_light(color: i32) -> bool;
    }
    unsafe { native_contrast_color_util_sdk_is_color_light(color) }
}
