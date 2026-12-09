// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
use std::ffi::c_void;

pub type Release = unsafe extern "C" fn(*mut c_void);

#[repr(C)]
pub struct LocalView {
    pub lease: *const c_void,
    pub context: *mut c_void,
    pub table: *const c_void,
}
