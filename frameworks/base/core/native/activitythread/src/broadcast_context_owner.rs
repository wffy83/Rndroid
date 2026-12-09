// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! ActivityThread's original per-thread intent-being-broadcast diagnostic slot.
//! Manifest receiver entry, normal exit and fatal exit use this same loaded owner.
use std::cell::RefCell;
use std::ffi::c_void;

thread_local! {
    static ACTION: RefCell<Option<String>> = const { RefCell::new(None) };
}

#[no_mangle]
unsafe extern "C" fn native_activity_thread_broadcast_action_set(bytes: *const u8, length: usize) {
    let action = if bytes.is_null() {
        None
    } else {
        Some(std::str::from_utf8_unchecked(std::slice::from_raw_parts(bytes, length)).to_owned())
    };
    ACTION.with(|current| *current.borrow_mut() = action);
}

#[no_mangle]
unsafe extern "C" fn native_activity_thread_broadcast_action_read(
    context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
) {
    // A reader callback may reenter ActivityThread; release the TLS borrow first.
    let action = ACTION.with(|current| current.borrow().clone());
    if let Some(action) = action {
        receive(context, action.as_ptr(), action.len());
    }
}
