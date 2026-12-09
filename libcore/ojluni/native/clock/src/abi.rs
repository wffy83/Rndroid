// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless reference to the original CoreOj Clock allocation, never APP Clock state.
use std::ffi::c_void;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ClockReference {
    pub data: *const c_void,
    pub retain: unsafe extern "C" fn(*const c_void),
    pub release: unsafe extern "C" fn(*const c_void),
}
