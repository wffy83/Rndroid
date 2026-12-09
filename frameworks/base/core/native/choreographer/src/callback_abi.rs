// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/Choreographer.java
// Copyright (C) 2011 The Android Open Source Project

//! One C-shaped action reference shared by Choreographer and its original consumers.
//! The allocating consumer owns the closure and its code; the process-shared Choreographer
//! retains only this narrow reference until the callback executes or is removed.
use native_application_abi::SharedReference;
use std::ffi::c_void;

#[repr(C)]
pub struct Callback {
    pub object: SharedReference,
    pub invoke: unsafe extern "C" fn(*const c_void, i64) -> *mut c_void,
}

impl Clone for Callback {
    fn clone(&self) -> Self { Self { object: self.object.clone(), invoke: self.invoke } }
}
