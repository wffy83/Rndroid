// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/policy/ScreenDecorationsUtils.java
// Copyright (C) 2018 The Android Open Source Project

//! Stateless platform-private ScreenDecorationsUtils SDK; original owner stays Frame.
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::Resources;
use native_view_client::ConstructorContext;
use std::ffi::c_void;
extern "C" {
    fn native_screen_decorations_sdk_supports_rounded_corners(
        resources: *const c_void,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_screen_decorations_sdk_window_corner_radius(
        context: *const ConstructorContext,
        output: *mut f32,
    ) -> *mut c_void;
}
/// Reads the support configuration through the same original Resources owner.
pub fn supports_rounded_corners_on_windows(resources: &Resources) -> Result<bool, CallbackFailure> {
    let mut output = false;
    unsafe {
        checked(native_screen_decorations_sdk_supports_rounded_corners(
            resources.borrowed_handle(),
            &mut output,
        ))?;
    }
    Ok(output)
}
/// Same original Context/Resources/Display owner and source through return.
pub fn window_corner_radius(context: &ConstructorContext) -> Result<f32, CallbackFailure> {
    let mut output = 0.0;
    // The constructor context already carries the original receiver and its source.
    unsafe { checked(native_screen_decorations_sdk_window_corner_radius(context, &mut output)) }?;
    Ok(output)
}
unsafe fn checked(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() {
        Ok(())
    } else {
        Err(CallbackFailure::from_owned_handle(failure))
    }
}
