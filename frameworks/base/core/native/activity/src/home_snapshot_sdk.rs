// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! ActivityClient's actual invalidateHomeTaskSnapshot API. The Native input
//! carries the original wrapper's nullable Activity/getActivityToken argument;
//! no replacement controller, Task or snapshot state is constructed here.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// # Safety
/// Same retained Activity/complete caller source, including UI_HELPER callers.
/// Only its resident Framework token field is read; no APP MAIN payload borrow.
// API: M:android.app.ActivityClient#invalidateHomeTaskSnapshot(android.os.IBinder)
#[no_mangle]
pub unsafe extern "C" fn native_activity_client_sdk_invalidate_home_task_snapshot(activity:*const Reference)->*mut c_void{
    let result=(||{
        let activity=activity.as_ref().map(|activity|super::receiver(activity)).transpose()?;
        let token=activity.as_ref().and_then(|activity|activity.activity_token());
        crate::native_activity_task_manager_framework::activity_client::ActivityClient::get_instance()
            .invalidate_home_task_snapshot(token.as_ref())
    })();
    result
        .err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
