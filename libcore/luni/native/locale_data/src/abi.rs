// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use std::ffi::c_void;

#[repr(C)]
pub struct Outcome {
    pub code: i32,
    pub detail: i32,
    pub value: *mut c_void,
}
