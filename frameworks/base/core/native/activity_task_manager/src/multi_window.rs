// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityTaskManager.java
// Copyright (C) 2018 The Android Open Source Project

//! ActivityTaskManager's original static multi-window eligibility, not an ATMS capability cache.
use native_handler_runtime::CallbackFailure;
/// The supplied original Context's two reached calls; implementation remains on ContextImpl.
pub trait MultiWindowContext {
    /// Context.getDisplay().getRealMetrics on one newly constructed local output.
    fn real_display_metrics(&self) -> Result<(i32, i32, f32), CallbackFailure>;
    /// Original PackageManager.hasSystemFeature(FEATURE_WATCH).
    fn is_watch(&self) -> Result<bool, CallbackFailure>;
}
fn system_bool(id: u32) -> Result<bool, CallbackFailure> {
    native_system_resources_client::system_boolean_classified(id).map_err(|mut error| {
        match error.original.take() {
            Some(original) => native_binder_failure_sdk::status_to_callback_failure(
                binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
            None => CallbackFailure::new(error),
        }
    })
}
/// Original supportsMultiWindow: watch is evaluated before the low-RAM short circuit.
pub fn supports_multi_window(context: &dyn MultiWindowContext) -> Result<bool, CallbackFailure> {
    let watch = context.is_watch()?;
    let low_ram = crate::native_activity_manager_framework::is_low_ram_device_static().map_err(CallbackFailure::new)?;
    if low_ram && !watch { return Ok(false); }
    system_bool(native_system_resources_client::styleables::CONFIG_SUPPORTSMULTIWINDOW)
}
/// Original supportsSplitScreenMultiWindow, including Java float-to-int casts.
pub fn supports_split_screen_multi_window(context: &dyn MultiWindowContext) -> Result<bool, CallbackFailure> {
    let (width, height, density) = context.real_display_metrics()?;
    let width_dp = (width as f32 / density) as i32;
    let height_dp = (height as f32 / density) as i32;
    if width_dp.max(height_dp) < 440 { return Ok(false); }
    if !supports_multi_window(context)? { return Ok(false); }
    system_bool(native_system_resources_client::styleables::CONFIG_SUPPORTSSPLITSCREENMULTIWINDOW)
}
