// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/MotionEvent.java
// Copyright (C) 2007 The Android Open Source Project

//! Original no-argument raw coordinate getters, over the same native event and
//! existing validated MotionPoint bridge. No transform or event copy is added.
use super::sdk::{borrowed, output};
use std::ffi::c_void;

/// # Safety
/// Borrow the actual Frame event (or null), with writable output until return.
// API: M:android.view.MotionEvent#getRawX()
#[no_mangle]
pub unsafe extern "C" fn native_motion_event_sdk_get_raw_x(event: *const c_void, out: *mut f32) -> *mut c_void {
    output(borrowed(event).and_then(|event| event.point(0)).map(|point| point.raw_x), out)
}

/// # Safety
/// Borrow the actual Frame event (or null), with writable output until return.
// API: M:android.view.MotionEvent#getRawY()
#[no_mangle]
pub unsafe extern "C" fn native_motion_event_sdk_get_raw_y(event: *const c_void, out: *mut f32) -> *mut c_void {
    output(borrowed(event).and_then(|event| event.point(0)).map(|point| point.raw_y), out)
}
