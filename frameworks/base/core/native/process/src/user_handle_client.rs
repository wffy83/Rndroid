// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Process.java
// Copyright (C) 2006 The Android Open Source Project

//! Pure Process.myUserHandle SDK; no process/cache state is duplicated here.
use native_handler_runtime::CallbackFailure;
/// Returns the canonical UserHandle for this process's actual user id.
pub fn my_user_handle()->Result<native_user_handle_sdk::UserHandle,CallbackFailure>{
    extern "C"{fn native_process_sdk_my_user_handle_object(output:*mut native_application_abi::Reference)->*mut std::ffi::c_void;}
    let mut output=std::mem::MaybeUninit::uninit();let failure=unsafe{native_process_sdk_my_user_handle_object(output.as_mut_ptr())};
    if !failure.is_null(){return Err(unsafe{CallbackFailure::from_owned_handle(failure)});}
    let output=unsafe{output.assume_init()};
    Ok(unsafe{native_user_handle_sdk::UserHandle::from_borrowed_reference(&output)})
}
