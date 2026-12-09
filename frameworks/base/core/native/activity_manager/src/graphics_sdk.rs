// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityManager.java
// Copyright (C) 2007 The Android Open Source Project

//! Original ActivityManager.isHighEndGfx API, not another graphics policy.
use std::ffi::c_void;
/// Reads the original ActivityManager static's same SystemProperties owner.
/// # Safety
/// Output is writable and remains unread if the original property call fails.
// API: M:android.app.ActivityManager#isRunningInTestHarness()
#[no_mangle]
pub unsafe extern "C" fn native_activity_manager_sdk_test_harness(output:*mut bool)->*mut c_void{
    match crate::native_system_properties_read_sdk::get_boolean("ro.test_harness",false){
        Ok(value)=>{output.write(value);std::ptr::null_mut()},Err(error)=>error.into_owned_handle()
    }
}
/// # Safety
/// Writable output; failure leaves the primitive result unread.
// API: M:android.app.ActivityManager#isHighEndGfx()
#[no_mangle]
pub unsafe extern "C" fn native_activity_manager_sdk_high_end_gfx(output:*mut bool)->*mut c_void{
    match super::is_high_end_gfx(){Ok(value)=>{output.write(value);std::ptr::null_mut()},Err(error)=>error.into_owned_handle()}
}

/// Original WindowController's IActivityManager.setHasTopUi on the shared AMS reference.
// API: M:android.app.IActivityManager#setHasTopUi(boolean)
#[no_mangle]
pub extern "C" fn native_activity_manager_sdk_set_has_top_ui(enabled: bool) -> *mut c_void {
    crate::native_activity_manager_platform_client::set_has_top_ui(enabled)
        .err().map_or(std::ptr::null_mut(), |failure| failure.into_owned_handle())
}
