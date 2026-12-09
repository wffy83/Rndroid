// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/inputmethodservice/InputMethodService.java
// Copyright (C) 2007-2008 The Android Open Source Project

//! Stateless InputMethodService static API SDK; no IME owner lives in the APP.
use native_handler_runtime::CallbackFailure;
/// Reads the original static IME gestural-navigation-button capability.
pub fn can_ime_render_gestural_nav_buttons()->Result<bool,CallbackFailure>{
    extern "C"{fn native_input_method_service_sdk_can_render_gestural_nav_buttons(out:*mut bool)->*mut std::ffi::c_void;}
    let mut value=std::mem::MaybeUninit::uninit();let failure=unsafe{
        native_input_method_service_sdk_can_render_gestural_nav_buttons(value.as_mut_ptr())};
    if failure.is_null(){Ok(unsafe{value.assume_init()})}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
}
