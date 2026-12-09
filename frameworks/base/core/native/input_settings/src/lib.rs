// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/hardware/input/InputSettings.java
// Copyright (C) 2023 The Android Open Source Project

//! Original InputSettings.isStylusPointerIconEnabled used by the real Root ctor.
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
use native_handler_runtime::CallbackFailure;
use crate::native_view::ViewContext;

/// Read this same Context's actual resource first; only false reads InputProperties.
/// # Safety
/// Invoke the actual virtual Resources getter on this Context's main callback
/// owner, retaining the whole Context/component/image through the return.
pub unsafe fn is_stylus_pointer_icon_enabled(context: &dyn ViewContext)
    -> Result<bool, CallbackFailure> {
    let resources = context.view_resources()?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let enabled = resources.boolean(native_system_resources_client::styleables
        ::CONFIG_ENABLESTYLUSPOINTERICON).map_err(|mut error| match error.original.take() {
            Some(original) => native_binder_failure_sdk::status_to_callback_failure(
                binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
            None => CallbackFailure::new(error),
        })?;
    if enabled { return Ok(true); }
    let value = native_system_properties::get("persist.debug.input.force_enable_stylus_pointer_icon")
        .map_err(CallbackFailure::new)?;
    // Generated InputProperties.tryParseBoolean accepts exactly 0/1 and
    // case-insensitive false/true; getBoolean's y/yes/on aliases do not apply.
    Ok(value == "1" || value.eq_ignore_ascii_case("true"))
}
