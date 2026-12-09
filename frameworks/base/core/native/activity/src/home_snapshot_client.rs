// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! SDK for the original ActivityClient home-task snapshot request.
use super::ActivityTaskReference;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;

/// Invalidates the home snapshot through the original nullable Activity token.
pub fn invalidate_home_task_snapshot(activity: Option<&ActivityTaskReference>)
    -> Result<(), CallbackFailure> {
    extern "C" {
        fn native_activity_client_sdk_invalidate_home_task_snapshot(activity: *const Reference)
            -> *mut std::ffi::c_void;
    }
    let activity = activity.map_or(std::ptr::null(), |activity| activity.as_source());
    let failure = unsafe { native_activity_client_sdk_invalidate_home_task_snapshot(activity) };
    if failure.is_null() { Ok(()) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
