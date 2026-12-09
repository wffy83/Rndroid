// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CharsetEncoderICU REPLACE (StreamEncoder) and REPORT (ZipCoder) paths.
#![allow(missing_docs)]
use std::ffi::c_char;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CoderResult {
    // 0 underflow, 1 overflow, 2 malformed, 3 unmappable, 4 original ICU error,
    // 5 original CharsetEncoder illegal state. detail retains error/length/state.
    pub kind: i32,
    pub detail: i32,
    pub input: i32,
    pub output: i32,
}
/// Original IcuUtilities declaration and static diagnostic operands, selected by C++.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct IcuFailure {
    pub kind: i32,
    pub operation: *const c_char,
    pub error_name: *const c_char,
}
impl IcuFailure {
    pub const fn success() -> Self {
        Self { kind: 0, operation: std::ptr::null(), error_name: std::ptr::null() }
    }
}
/// CharsetEncoderICU's finally-committed positions accompany any native failure.
#[repr(C)]
pub struct EncoderResult {
    pub coder: CoderResult,
    pub failure: IcuFailure,
}
