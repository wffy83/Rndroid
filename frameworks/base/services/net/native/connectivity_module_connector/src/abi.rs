// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/net/java/android/net/ConnectivityModuleConnector.java
// Copyright (C) 2019 The Android Open Source Project

//! ConnectivityModuleConnector's original listener object reference.
use std::ffi::c_void;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Listener {
    pub identity: *const c_void,
    pub data: *const c_void,
    pub retain: unsafe extern "C" fn(*const c_void),
    pub release: unsafe extern "C" fn(*const c_void),
    pub on_failure: unsafe extern "C" fn(*const c_void, *const u8, usize) -> *mut c_void,
}
unsafe impl Send for Listener {}
unsafe impl Sync for Listener {}
