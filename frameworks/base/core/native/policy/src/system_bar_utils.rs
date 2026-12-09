// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/policy/SystemBarUtils.java
// Copyright (C) 2021 The Android Open Source Project

//! Original shared SystemBarUtils selected Resources/cutout overload.
use native_display_info_sdk::CutoutReference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
use crate::native_system_resources::package_resources::{ResourceReader, resource_read_error};
mod system_bar_utils_rotation;
pub use system_bar_utils_rotation::status_bar_height_for_rotation;

mod resources {
    include!(concat!(env!("OUT_DIR"), "/system_bar_utils_resource_ids.rs"));
}

/// Original getStatusBarHeight(Resources, DisplayCutout), preserving resource
/// read before either cutout read and Java's wrapping integer addition.
fn status_bar_height(resources: &ResourceReader<'_>,
    cutout: Option<&CutoutReference>) -> Result<i32, CallbackFailure> {
    let default_size = resources.dimension(resources::STATUS_BAR_HEIGHT_DEFAULT)
        .map_err(|cause| resource_read_error(cause).into_callback_failure())?;
    let safe_top = cutout.map_or(0, |value| value.safe_inset(1));
    let waterfall_top = cutout.map_or(0, |value| value.waterfall_insets()[1]);
    Ok(safe_top.max(default_size.wrapping_add(waterfall_top)))
}

/// Synchronous original API call over its existing Resources handle and same
/// constructor-issued cutout; no Resources/Display state is retained here.
/// # Safety
/// resources is the borrowed original System/Package Resources API handle,
/// kept alive by its SDK object lease. cutout and output are valid for this call.
// API: M:com.android.internal.policy.SystemBarUtils#getStatusBarHeight(android.content.res.Resources,android.view.DisplayCutout)
#[no_mangle]
pub unsafe extern "C" fn native_system_bar_utils_sdk_get_status_bar_height(
    resources: *const c_void, cutout: *const CutoutReference, output: *mut i32) -> *mut c_void {
    let resources = ResourceReader::from_handle(resources);
    match status_bar_height(&resources, cutout.as_ref()) {
        Ok(value) => { *output = value; std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}
