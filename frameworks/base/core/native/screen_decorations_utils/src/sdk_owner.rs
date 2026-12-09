// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/policy/ScreenDecorationsUtils.java
// Copyright (C) 2018 The Android Open Source Project

//! ScreenDecorationsUtils' platform-private API exports in original Frame.
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// Reads the original window rounded-corner support flag from these same Resources.
/// # Safety
/// resources is a live loan issued by the paired Resources SDK; null encodes
/// its original System Resources handle. Retain that owner through the query
/// and failure release. output is writable and initialized only on success.
// API: M:com.android.internal.policy.ScreenDecorationsUtils#supportsRoundedCornersOnWindows(android.content.res.Resources)
#[no_mangle]
pub unsafe extern "C" fn native_screen_decorations_sdk_supports_rounded_corners(
    resources: *const c_void,
    output: *mut bool,
) -> *mut c_void {
    finish((|| {
        // Paired SDK borrows this actual Resources owner. Null is the existing
        // Resources::system() handle encoding, never a nullable Java argument.
        let resources = crate::native_system_resources::resources_from_handle(resources);
        output.write(
            crate::native_screen_decorations_utils::supports_rounded_corners_on_windows(&resources)?,
        );
        Ok(())
    })())
}
/// Original Context/Resources corner-radius query, with Display read after the support gate.
/// # Safety
/// context is this original Context's paired constructor facet, borrowed with its
/// complete object/component/code on the caller permitted by its virtual getters.
/// It may be a non-UI Context. Retain same Resources/Display sources through
/// the synchronous query and failure release; output is writable on success.
// API: M:com.android.internal.policy.ScreenDecorationsUtils#getWindowCornerRadius(android.content.Context)
#[no_mangle]
pub unsafe extern "C" fn native_screen_decorations_sdk_window_corner_radius(
    context: *const crate::native_view::object_abi::ConstructorContext,
    output: *mut f32,
) -> *mut c_void {
    finish((|| {
        let context = context
            .as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let active = crate::native_view::constructor_context::arguments(context)?;
        let result = (|| {
            let resources = active
                .context
                .view_resources()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            crate::native_screen_decorations_utils::window_corner_radius(&resources, || {
                let display = active
                    .context
                    .display_no_verify()?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                Ok(display.unique_id())
            })
        })();
        output.write(
            result?,
        );
        Ok(())
    })())
}
fn finish(result: Result<(), CallbackFailure>) -> *mut c_void {
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
