// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityManager.java
// Copyright (C) 2007 The Android Open Source Project

//! Pure SDK for ActivityManager's original shared static queries.
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};
extern "C" {
    fn native_activity_manager_sdk_high_end_gfx(output: *mut bool) -> *mut c_void;
    fn native_activity_manager_sdk_test_harness(output: *mut bool) -> *mut c_void;
}
fn read_boolean(call: unsafe extern "C" fn(*mut bool) -> *mut c_void)
    -> Result<bool, CallbackFailure> {
    let mut output = MaybeUninit::uninit();
    let failure = unsafe { call(output.as_mut_ptr()) };
    if failure.is_null() { Ok(unsafe { output.assume_init() }) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
/// Original ActivityManager.isHighEndGfx decision from the same shared Framework owner.
pub fn is_high_end_gfx() -> Result<bool, CallbackFailure> {
    read_boolean(native_activity_manager_sdk_high_end_gfx)
}
/// Original ActivityManager.isRunningInTestHarness, including its false fallback
/// and original property failure. This does not link the Framework Binder provider.
pub fn is_running_in_test_harness() -> Result<bool, CallbackFailure> {
    read_boolean(native_activity_manager_sdk_test_harness)
}

/// The original SystemUI window's calling-process top-UI state in AMS.
pub fn set_has_top_ui(enabled: bool) -> Result<(), CallbackFailure> {
    extern "C" { fn native_activity_manager_sdk_set_has_top_ui(enabled: bool) -> *mut c_void; }
    let failure = unsafe { native_activity_manager_sdk_set_has_top_ui(enabled) };
    if failure.is_null() { Ok(()) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
