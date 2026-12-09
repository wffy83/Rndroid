// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/Messenger.java
//   Copyright (C) 2006 The Android Open Source Project

//! Handler.mMessenger's narrow reference boundary. The Binder owner remains responsible for
//! the object and its reference accounting; Handler stores neither Binder Rust layout nor state.
use std::ffi::c_void;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MessengerReference {
    pub data: *const c_void,
    pub retain: Option<unsafe extern "C" fn(*const c_void)>,
    pub release: Option<unsafe extern "C" fn(*const c_void)>,
}
impl MessengerReference {
    pub const EMPTY: Self = Self { data: std::ptr::null(), retain: None, release: None };
}

/// Constructs the original MessengerImpl under the queue lock. The factory adopts the owned
/// send-target handle even on failure. It may only construct/retain the Binder and its target,
/// not send a message, invoke a callback or publish the Binder while construction is incomplete.
/// Null return is success and transfers one reference into output; nonnull transfers the
/// original Runtime CallbackFailure and leaves output empty.
pub type MessengerFactory = unsafe extern "C" fn(
    *mut c_void, *const c_void, *mut MessengerReference,
) -> *mut c_void;
