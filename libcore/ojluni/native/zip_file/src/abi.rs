// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! ZipFile's UTF-8 OPEN_READ resource constructor. No ZIP service or parser state here.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_zip_file_abi;
#[cfg(not(native_framework_libcore))]
extern crate native_close_guard_abi;
#[cfg(not(native_framework_libcore))]
extern crate native_inflater_abi;

use std::ffi::{c_char, c_void};
/// Stream operation result. Zero is a value; other codes name original producer gates:
/// 1 null entry; 2 closed ZipFile (IllegalState); 3 uninitialized ZipFile; 4 ZipCoder failure;
/// 5 allocation; 6 invalid compression; 7 raw ZipFile closed (ZipException); 8 null array;
/// 9 bounds; 10 native ZIP read; 11 native IO read; 12 original Inflater failure;
/// 13 caught DataFormat -> ZipException; 14 unexpected ZLIB EOF; 15 stream closed (IOException);
/// 16 null getEntry name.
/// No Java hierarchy emulation; original diagnostics/payloads remain with their producers.
#[repr(C)]
pub struct StreamResult {
    pub code: i32,
    pub value: i64,
    pub error_number: i32,
    pub message: *const c_char,
    pub inflater: crate::native_inflater_abi::Result,
    /// Owned original ZipCoder result, if conversion threw.
    pub coder: *mut c_void,
    /// Failed construction's original raw input / Inflater allocations, not a usable stream.
    /// Must pass to open_error_finalize before result_dispose; finalization errors are separate
    /// from the original operation error, just as their original lifecycle callbacks are.
    pub pending: *mut c_void,
}
impl StreamResult {
    pub fn value(value: i64) -> Self { Self { code: 0, value, error_number: 0,
        message: std::ptr::null(), inflater: crate::native_inflater_abi::Result::value(0),
        coder: std::ptr::null_mut(), pending: std::ptr::null_mut() } }
    pub fn error(code: i32, message: *const c_char) -> Self {
        Self { code, message, ..Self::value(0) }
    }
}
/// Original immutable FileTime.from(value, unit) value; no eager milliseconds conversion.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct EntryTime {
    /// 0 absent, 1 seconds, 2 microseconds (ZipUtils Windows epoch conversion).
    pub unit: i32,
    pub value: i64,
}
#[repr(C)]
pub struct EntryView {
    pub name: *const u16, pub name_length: usize,
    pub flags: i32, pub method: i32,
    pub dos_time: i64, pub crc: i64, pub size: i64, pub compressed_size: i64,
    pub extra: *const u8, pub extra_length: usize,
    pub comment: *const u16, pub comment_length: usize,
    /// Modification, access and creation times from the original extra-field parser.
    pub times: [EntryTime; 3],
}
#[repr(C)]
pub struct View {
    /// 0 success; 1 File null pathname; 2 allocation; 3 original File query failure;
    /// 4 FileNotFound (errno/path); 5 original ZIP open message; 6 generic ZIP open error;
    /// 7 original CloseGuard reporter failure; 8 stream close failure (borrowed stream below);
    /// 9 original File/UnixFileSystem initialization failure.
    pub code: i32,
    pub error_number: i32,
    /// Owned by the result, borrowed until result_destroy; null when original message is null.
    pub message: *const c_char,
    /// Normalized original File pathname retained on native open failure, including NUL units.
    pub path: *const u16,
    pub path_length: usize,
    /// Same File producer's complete failure graph, borrowed until result_destroy.
    /// Present for codes 1/2/3/9 when File produced the failure. Do not destroy this
    /// borrowed reference or replace it with a newly constructed exception.
    pub file_failure: *const native_file_path_client::FailureReference,
    pub guard_failure: *const crate::native_close_guard_abi::Failure,
    pub stream: *const StreamResult,
}
extern "C" {
    /// String overload: File(String) precedes ZipFile field initialization. Selected original
    /// OPEN_READ/UTF-8 only, no OPEN_DELETE or arbitrary charset facade. Output may contain a
    /// partially constructed owner on failure; caller must finalize/close then release it.
    /// path is null or a readable UTF-16 span <= i32::MAX; output is writable/non-null and
    /// exclusively borrowed until this call returns (including callbacks during construction).
    pub fn native_zip_file_create_read(path: *const u16, length: usize,
        enable_validator: bool, output: *mut *const c_void) -> *mut c_void;
    pub fn native_zip_file_owner_retain(owner: *const c_void);
    /// Release only after close/finalization; reference release itself does not hide errors.
    pub fn native_zip_file_owner_release(owner: *const c_void);
    pub fn native_zip_file_owner_close(owner: *const c_void) -> StreamResult;
    pub fn native_zip_file_owner_finalize(owner: *const c_void) -> *mut c_void;
    pub fn native_zip_file_result_view(result: *const c_void, view: *mut View);
    pub fn native_zip_file_result_destroy(result: *mut c_void);
    /// JarFile's inherited synchronized(this) uses this SAME ZipFile monitor. Callback is
    /// synchronous, non-unwinding and may reenter ZipFile operations; no Rust mutable borrow
    /// may span it. Owner remains retained by the caller throughout.
    pub fn native_zip_file_with_monitor(owner: *const c_void, context: *mut c_void,
        action: unsafe extern "C" fn(*mut c_void) -> StreamResult) -> StreamResult;
    /// Original JarFile native getMetaInfEntryNames snapshot; successful null means no names.
    /// Entire original NewStringUTF array is constructed before its consumer scans any suffix.
    pub fn native_zip_file_meta_names(owner: *const c_void, output: *mut *const c_void) -> StreamResult;
    pub fn native_zip_file_meta_names_count(names: *const c_void) -> usize;
    /// Returned UTF-16 is borrowed from the non-null live snapshot; index < count.
    pub fn native_zip_file_meta_names_at(names: *const c_void, index: usize,
        length: *mut usize) -> *const u16;
    pub fn native_zip_file_meta_names_release(names: *const c_void);
    /// Original getEntry(name), preserving the requested name even on slash fallback.
    pub fn native_zip_file_get_entry(owner: *const c_void, name: *const u16,
        length: usize, output: *mut *const c_void) -> StreamResult;
    pub fn native_zip_file_entry_retain(entry: *const c_void);
    pub fn native_zip_file_entry_release(entry: *const c_void);
    pub fn native_zip_file_entry_view(entry: *const c_void, view: *mut EntryView);
    /// Actual detached ZipEntry value (null denotes null entry).
    /// Returns success/null stream when absent; output is exclusively borrowed for this call.
    /// On failure a non-null output is only for close/finalize/release, NEVER read/available.
    pub fn native_zip_file_get_input_stream(owner: *const c_void, entry: *const c_void,
        output: *mut *const c_void) -> StreamResult;
    pub fn native_zip_file_stream_retain(stream: *const c_void);
    /// Caller closes/finalizes before releasing its last reference; reads may overlap close,
    /// but the original unsynchronized InflaterInputStream has only one reading consumer.
    pub fn native_zip_file_stream_release(stream: *const c_void);
    pub fn native_zip_file_stream_read(stream: *const c_void, bytes: *mut u8,
        capacity: i32, offset: i32, count: i32) -> StreamResult;
    pub fn native_zip_file_stream_available(stream: *const c_void) -> StreamResult;
    /// Also implements the original stream's finalize (both directly call close).
    pub fn native_zip_file_stream_close(stream: *const c_void) -> StreamResult;
    /// Finalizes only original allocations left by failed getInputStream construction.
    /// Consumes pending once, independently of the original failure retained in result.
    pub fn native_zip_file_open_error_finalize(result: *mut StreamResult) -> StreamResult;
    /// Destroys operation-owned diagnostics only; pending must already have been finalized.
    pub fn native_zip_file_stream_result_dispose(result: *mut StreamResult);
}
