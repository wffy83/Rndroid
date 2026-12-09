// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless C-ABI client of ActivityThread's current manifest broadcast action.

#[cfg(not(native_framework_libcore))]
extern crate self as native_activity_thread_broadcast_context_client;

use std::ffi::c_void;

extern "C" {
    fn native_activity_thread_broadcast_action_set(bytes: *const u8, length: usize);
    fn native_activity_thread_broadcast_action_read(
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
    );
}

/// ActivityThread.handleReceiver enters the action and clears it on exit, never restores a parent.
pub fn set_current_action(action: Option<&str>) {
    let (bytes, length) = action.map_or((std::ptr::null(), 0), |action| {
        (action.as_ptr(), action.len())
    });
    unsafe { native_activity_thread_broadcast_action_set(bytes, length) }
}

/// Reads the action on this OS thread; an absent action remains null rather than an empty string.
pub fn current_action() -> Option<String> {
    unsafe extern "C" fn receive(context: *mut c_void, bytes: *const u8, length: usize) {
        *context.cast::<Option<String>>() = Some(
            std::str::from_utf8_unchecked(std::slice::from_raw_parts(bytes, length)).to_owned(),
        );
    }
    let mut result: Option<String> = None;
    unsafe {
        native_activity_thread_broadcast_action_read(
            (&mut result as *mut Option<String>).cast(),
            receive,
        );
    }
    result
}
