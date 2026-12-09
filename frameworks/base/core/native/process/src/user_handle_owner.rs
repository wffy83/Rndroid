// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Process.java
// Copyright (C) 2006 The Android Open Source Project

//! Process.myUserHandle, on the same canonical Framework UserHandle cache.
#[cfg(native_framework_libcore)]
use crate::{native_process_uid, native_user_handle};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
/// # Safety
/// output transfers one owned canonical UserHandle; CF is owned on failure.
// API: M:android.os.Process#myUserHandle()
#[no_mangle]
pub unsafe extern "C" fn native_process_sdk_my_user_handle_object(output:*mut Reference)->*mut std::ffi::c_void{
    let user=native_user_handle::get_user_id(native_process_uid::my_uid());
    crate::native_user_handle_object::of(user).map(|handle|output.write(crate::native_user_handle_object::reference(handle)))
        .err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
