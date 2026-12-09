// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! ZipCoder's selected UTF-8 name conversion; encoder and decoder remain separate ICU owners.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_zip_coder_abi;

use std::ffi::c_void;
#[repr(C)]
pub struct View {
    /// 0 bytes; 1 original IllegalArgumentException(CoderResult.toString());
    /// 2 allocation; 3 original codec/ICU failure; 4 null input at its original gate.
    pub code: i32,
    pub coder_kind: i32,
    pub coder_detail: i32,
    pub bytes: *const u8,
    pub length: usize,
    /// Decoded String storage; only populated for a successful toString result.
    pub units: *const u16,
    pub units_length: usize,
    /// Borrowed original encoder Throwable/failed-constructor completion. A present
    /// payload belongs to the encoded result and stays alive until result_destroy;
    /// ZipFile's owned coder result therefore retains the same Throwable/cause graph.
    /// Decoder's existing raw-code path is not changed by this encoder-only batch.
    pub original: *const native_block_guard_abi::Failure,
}
extern "C" {
    pub fn native_zip_coder_create_utf8() -> *mut c_void;
    /// Caller serializes with original ZipFile.this; input is null or readable UTF-16.
    /// Result owns bytes or original error classification; no Java diagnostic substitute.
    pub fn native_zip_coder_get_bytes(coder: *mut c_void, input: *const u16,
        length: usize) -> *mut c_void;
    /// Selected whole-array UTF-8 toString; length <= i32::MAX and bytes readable when non-null.
    /// Like the original two-argument method, length zero returns empty even with null bytes.
    pub fn native_zip_coder_to_string(coder: *mut c_void, bytes: *const u8,
        length: usize) -> *mut c_void;
    pub fn native_zip_coder_result_view(result: *const c_void, view: *mut View);
    pub fn native_zip_coder_result_destroy(result: *mut c_void);
    pub fn native_zip_coder_destroy(coder: *mut c_void);
}
