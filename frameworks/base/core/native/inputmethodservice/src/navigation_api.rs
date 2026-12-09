// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/inputmethodservice/InputMethodService.java
// Copyright (C) 2007-2008 The Android Open Source Project

//! InputMethodService.canImeRenderGesturalNavButtons, same Framework owner.
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
use native_handler_runtime::CallbackFailure;
/// Original @AnyThread property read, not NavigationBarController construction.
pub fn can_ime_render_gestural_nav_buttons()->Result<bool,CallbackFailure>{
    native_system_properties::get_boolean("persist.sys.ime.can_render_gestural_nav_buttons",true)
        .map_err(CallbackFailure::new)
}
/// # Safety
/// output is an exclusive bool slot; a nonnull result transfers one owned CF.
// API: M:android.inputmethodservice.InputMethodService#canImeRenderGesturalNavButtons()
#[no_mangle]
pub unsafe extern "C" fn native_input_method_service_sdk_can_render_gestural_nav_buttons(output:*mut bool)->*mut std::ffi::c_void{
    can_ime_render_gestural_nav_buttons().map(|value|output.write(value)).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
