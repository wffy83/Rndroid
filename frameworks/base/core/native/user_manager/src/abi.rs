// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/UserManager.java
// Copyright (C) 2012 The Android Open Source Project

//! Narrow original UserManager/UMS mode query ABI, with no copied mode state or registry.
#![allow(missing_docs)]
pub use native_context_abi::StatusRef;
use std::ffi::c_void;
pub const USER_DESCRIPTOR: &str = "com.android.server.pm.nativeuser.INativeUser";
// kind: 0 unchanged/OK; 1 rethrowFromSystemServer DeadSystemRuntimeException;
// 2 rethrowFromSystemServer RuntimeException. Status retains the original producer cause.
pub type Complete = unsafe extern "C" fn(*mut c_void, StatusRef, bool, u8);
#[repr(C)]
pub struct UserModeTable {
    pub is_headless: unsafe extern "C" fn(*mut c_void, Complete, *mut c_void),
}
