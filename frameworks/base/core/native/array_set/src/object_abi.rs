// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/ArraySet.java
// Copyright (C) 2013 The Android Open Source Project

//! Pure declaration for ArraySet's reached inherited-Object element family.
use native_application_abi::{Reference, SharedReference};
use std::ffi::c_void;
pub type Hash = unsafe extern "C" fn(*const c_void, *mut i32) -> *mut c_void;
pub type Equals = unsafe extern "C" fn(*const c_void, *const Reference, *mut bool) -> *mut c_void;
#[repr(C)]
pub struct Value {
    pub object: SharedReference,
    pub identity: usize,
    pub hash: i32,
    pub hash_code: Option<Hash>,
    pub equals: Option<Equals>,
}
