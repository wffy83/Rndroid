// Copyright (C) 2010 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Stateless calls into the original shared CaseMapper owner.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_case_mapper_abi;

use std::ffi::c_void;
#[repr(C)]
pub struct View {
    /// 0 success; 1 allocation; 2 original ICU peer failure (native_error).
    pub error: i32,
    pub native_error: i32,
    /// True means the original String identity; no borrowed input pointer is retained.
    pub same: u8,
    pub units: *const u16,
    pub length: usize,
}
extern "C" {
    /// Non-null UTF-16 input, at most 65535 units on the selected META-INF path.
    pub fn native_case_mapper_english(input: *const u16, length: usize) -> *mut c_void;
    pub fn native_case_mapper_result_view(result: *const c_void, view: *mut View);
    pub fn native_case_mapper_result_destroy(result: *mut c_void);
}
