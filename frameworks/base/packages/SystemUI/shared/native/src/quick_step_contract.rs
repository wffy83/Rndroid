// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/shared/src/com/android/systemui/shared/system/QuickStepContract.java
// Copyright (C) 2019 The Android Open Source Project

//! Original SystemUI shared QuickStepContract delegates, not a policy copy.
use native_handler_runtime::CallbackFailure;
/// Original ScreenDecorationsUtils support query on the same Resources object.
pub fn supports_rounded_corners_on_windows(resources:&native_system_resources_client::Resources)->Result<bool,CallbackFailure>{
    native_screen_decorations_utils_sdk::supports_rounded_corners_on_windows(resources)
}
/// Original ScreenDecorationsUtils radius query on this actual ConstructorContext.
/// # Safety
/// The caller roots the same Context/Resources and supplying component image
/// through the delegated resource calls, their callback failures and release RETURN.
pub unsafe fn window_corner_radius(context:&native_view_client::ConstructorContext)->Result<f32,CallbackFailure>{
    native_screen_decorations_utils_sdk::window_corner_radius(context)
}
