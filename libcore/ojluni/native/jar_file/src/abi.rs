// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! JarFile's selected read-only boot resource path. No ZIP or verifier authority is duplicated.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_jar_file_abi;
#[cfg(not(native_framework_libcore))]
extern crate native_zip_file_abi;

pub use crate::native_zip_file_abi::{EntryView, StreamResult, View as ConstructionView};
use std::ffi::c_void;
#[repr(C)]
pub struct Result {
    /// 0: original ZipFile outcome below; 1: owned CaseMapper failure;
    /// 2: INCOMPLETE signed-JAR branch, NOT an Android IOException or a verification result.
    /// No caller may turn 2 into unsigned success, absence or boot readiness.
    pub code: i32,
    pub zip: StreamResult,
    pub case_result: *mut c_void,
}
impl Result {
    pub fn zip(zip: StreamResult) -> Self {
        Self {
            code: 0,
            zip,
            case_result: std::ptr::null_mut(),
        }
    }
}
extern "C" {
    /// The original String/OPEN_READ constructor. Returns the original ZipFile construction
    /// result; inspect and destroy it via the two construction_result calls below. Output may
    /// be partial on failure and must be closed/finalized before release.
    pub fn native_jar_file_create_read(
        path: *const u16,
        length: usize,
        enable_validator: bool,
        verify: bool,
        output: *mut *const c_void,
    ) -> *mut c_void;
    pub fn native_jar_file_construction_result_view(
        result: *const c_void,
        view: *mut ConstructionView,
    );
    pub fn native_jar_file_construction_result_destroy(result: *mut c_void);
    pub fn native_jar_file_retain(owner: *const c_void);
    pub fn native_jar_file_release(owner: *const c_void);
    pub fn native_jar_file_close(owner: *const c_void) -> StreamResult;
    pub fn native_jar_file_finalize(owner: *const c_void) -> *mut c_void;
    pub fn native_jar_file_get_entry(
        owner: *const c_void,
        name: *const u16,
        length: usize,
        output: *mut *const c_void,
    ) -> StreamResult;
    pub fn native_jar_file_entry_retain(entry: *const c_void);
    pub fn native_jar_file_entry_release(entry: *const c_void);
    pub fn native_jar_file_entry_view(entry: *const c_void, view: *mut EntryView);
    /// Entry is an actual JarFileEntry or null. Null checking follows verifier discovery.
    /// Output on failure, if non-null, is only for close/finalize/release, never reading.
    pub fn native_jar_file_get_input_stream(
        owner: *const c_void,
        entry: *const c_void,
        output: *mut *const c_void,
    ) -> Result;
    pub fn native_jar_file_stream_retain(stream: *const c_void);
    pub fn native_jar_file_stream_release(stream: *const c_void);
    pub fn native_jar_file_stream_read(
        stream: *const c_void,
        bytes: *mut u8,
        capacity: i32,
        offset: i32,
        count: i32,
    ) -> StreamResult;
    pub fn native_jar_file_stream_available(stream: *const c_void) -> StreamResult;
    pub fn native_jar_file_stream_close(stream: *const c_void) -> StreamResult;
    /// Original partially allocated ZipFile stream/Inflater finalization; consume before dispose.
    pub fn native_jar_file_open_error_finalize(result: *mut Result) -> StreamResult;
    pub fn native_jar_file_result_dispose(result: *mut Result);
    pub fn native_jar_file_stream_result_dispose(result: *mut StreamResult);
}
