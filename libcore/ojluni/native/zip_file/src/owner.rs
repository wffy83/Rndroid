/*
 * Copyright (C) 2014 The Android Open Source Project
 * Copyright (c) 1995, 2015, Oracle and/or its affiliates. All rights reserved.
 * DO NOT ALTER OR REMOVE COPYRIGHT NOTICES OR THIS FILE HEADER.
 *
 * This code is free software; you can redistribute it and/or modify it
 * under the terms of the GNU General Public License version 2 only, as
 * published by the Free Software Foundation.  Oracle designates this
 * particular file as subject to the "Classpath" exception as provided
 * by Oracle in the LICENSE file that accompanied this code.
 *
 * This code is distributed in the hope that it will be useful, but WITHOUT
 * ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
 * FITNESS FOR A PARTICULAR PURPOSE.  See the GNU General Public License
 * version 2 for more details (a copy is included in the LICENSE file that
 * accompanied this code).
 *
 * You should have received a copy of the GNU General Public License version
 * 2 along with this work; if not, write to the Free Software Foundation,
 * Inc., 51 Franklin St, Fifth Floor, Boston, MA 02110-1301 USA.
 *
 * Please contact Oracle, 500 Oracle Parkway, Redwood Shores, CA 94065 USA
 * or visit www.oracle.com if you need additional information or have any
 * questions.
 */
//! ZipFile.java constructor and lifetime owner; original zip_util.c retains the shared C cache.
//! Selected boot-resource OPEN_READ, UTF-8 constructor; streams are paired in this same owner.
#![allow(missing_docs)]

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use native_core_libart::native_close_guard as guard;
use native_file_path_client::{FilePath, PathError, QueryError};
use native_monitor_client::Monitor;
#[cfg(native_framework_libcore)]
use crate::native_zip_coder as coder;
#[cfg(not(native_framework_libcore))]
use crate::native_zip_coder_abi as coder;
#[cfg(native_framework_libcore)]
use crate::native_zip_path_validator as validator;
#[cfg(not(native_framework_libcore))]
use crate::native_zip_path_validator_abi as validator;
use crate::native_zip_file_abi::View;
use crate::native_zip_file_abi::StreamResult;
mod stream;
mod entry;
#[cfg(native_framework_libcore)]
pub(super) use entry::{
    native_zip_file_entry_release, native_zip_file_entry_view, native_zip_file_get_entry,
    native_zip_file_get_input_stream,
};
#[cfg(native_framework_libcore)]
pub(super) use stream::{
    native_zip_file_open_error_finalize, native_zip_file_stream_available,
    native_zip_file_stream_close, native_zip_file_stream_read, native_zip_file_stream_release,
    native_zip_file_stream_result_dispose,
};
use stream::Streams;
use std::{cell::Cell, ffi::{c_char, c_void}, ptr, sync::{Arc, atomic::{AtomicBool, Ordering}}};

#[repr(C)]
struct Access {
    context: *mut c_void, enabled: u8,
    rejected: unsafe extern "C" fn(*mut c_void, *const c_char, i32, i32) -> u8,
}
#[repr(C)]
struct Open { file: *mut c_void, code: i32, error_number: i32, message: *mut c_char }
extern "C" {
    fn native_zip_file_open(path: *const c_char, modified: i64, mmap: u8, access: *const Access) -> Open;
    fn native_zip_file_close(file: *mut c_void);
    fn native_zip_file_message_free(message: *mut c_char);
    fn native_zip_file_total(file: *mut c_void) -> i32;
    fn native_zip_file_starts_with_loc(file: *mut c_void) -> u8;
    fn native_platform_string_encode(input: *const u16, length: usize, output: *mut c_char) -> usize;
    fn native_zip_file_meta_count(file: *mut c_void) -> i32;
    fn native_zip_file_meta_name(file: *mut c_void, index: i32) -> *const c_char;
    fn native_string_utf_length(input: *const c_char) -> usize;
    fn native_platform_string_decode(input: *const c_char, output: *mut u16) -> usize;
}
struct ZipFile {
    monitor: Monitor,
    jzfile: Cell<*mut c_void>,
    // The original final fields are assigned only after native open succeeds.
    name: Cell<Option<FilePath>>,
    total: Cell<i32>, locsig: Cell<bool>,
    close_requested: AtomicBool,
    guard: guard::CloseGuard,
    coder: *mut c_void,
    validator_enabled: bool,
    streams: Streams,
}
// jzfile and coder use this monitor; streams/cache retain their original independent monitors.
unsafe impl Send for ZipFile {}
unsafe impl Sync for ZipFile {}
impl ZipFile {
    unsafe fn close(&self) -> StreamResult {
        // Keep the original volatile read/write, not an atomic one-winner exchange.
        if self.close_requested.load(Ordering::SeqCst) { return StreamResult::value(0); }
        self.guard.close();
        self.close_requested.store(true, Ordering::SeqCst);
        let _lock = self.monitor.enter();
        let closed = self.streams.close();
        if closed.code != 0 { return closed; }
        let file = self.jzfile.replace(ptr::null_mut());
        if !file.is_null() { native_zip_file_close(file); }
        StreamResult::value(0)
    }
}
impl Drop for ZipFile {
    fn drop(&mut self) { unsafe {
        coder::native_zip_coder_destroy(self.coder);
    } }
}
enum Outcome {
    Success, FilePath(PathError), Allocation, FileQuery(QueryError), Native(Open, FilePath), Guard(guard::Failure),
    Stream(StreamResult),
}
impl Drop for Outcome {
    fn drop(&mut self) { unsafe { match self {
        Self::Native(open, _) if !open.message.is_null() => native_zip_file_message_free(open.message),
        Self::Guard(failure) if !failure.payload.is_null() => {
            if let Some(destroy) = failure.destroy { destroy(failure.payload); }
        },
        Self::Stream(value) => stream::native_zip_file_stream_result_dispose(value),
        _ => (),
    } } }
}
fn result(outcome: Outcome) -> *mut c_void { Box::into_raw(Box::new(outcome)).cast() }

// ZipFile.onZipEntryAccess: conversion must precede getInstance, which is repeated per entry.
// C readCEN catches/clears either conversion or callback failure before its restricted-name ZIP
// error. Do not preserve a single constructor snapshot or bypass decoding for the DEFAULT.
unsafe extern "C" fn rejected(context: *mut c_void, name: *const c_char,
    length: i32, _flags: i32) -> u8 {
    let owner = &*context.cast::<ZipFile>();
    let decoded = coder::native_zip_coder_to_string(owner.coder, name.cast(), length as usize);
    let mut view = std::mem::MaybeUninit::uninit();
    coder::native_zip_coder_result_view(decoded, view.as_mut_ptr());
    let view = view.assume_init();
    if view.code != 0 {
        coder::native_zip_coder_result_destroy(decoded);
        return 1;
    }
    #[cfg(native_framework_libcore)]
    let failure = validator::validate(std::slice::from_raw_parts(view.units, view.units_length));
    #[cfg(not(native_framework_libcore))]
    let failure = {
        let callback = validator::native_zip_path_validator_get();
        let failure = validator::native_zip_path_validator_invoke(callback, view.units, view.units_length);
        validator::native_zip_path_validator_release(callback);
        failure
    };
    coder::native_zip_coder_result_destroy(decoded);
    let failed = !failure.payload.is_null();
    if failed { if let Some(destroy) = failure.destroy { destroy(failure.payload); } }
    failed as u8
}

/// # Safety
/// path is nullable or readable for length UTF-16 units; output is non-null/writable.
#[no_mangle]
pub unsafe extern "C" fn native_zip_file_create_read(path: *const u16, length: usize,
    enable_validator: bool, output: *mut *const c_void) -> *mut c_void {
    *output = ptr::null();
    let file = match FilePath::new(if path.is_null() { None }
        else { Some(std::slice::from_raw_parts(path, length)) }) {
        Ok(file) => file,
        Err(error) => return result(Outcome::FilePath(error)),
    };
    // guard is initialized before the constructor body, as in ZipFile.java.
    let close_guard = guard::CloseGuard::get();
    #[cfg(native_framework_libcore)]
    let enabled = enable_validator && !validator::is_clear();
    #[cfg(not(native_framework_libcore))]
    let enabled = enable_validator && !validator::native_zip_path_validator_is_clear();
    let owner = Arc::new(ZipFile { monitor: Monitor::new(), jzfile: Cell::new(ptr::null_mut()),
        name: Cell::new(None), total: Cell::new(0), locsig: Cell::new(false),
        close_requested: AtomicBool::new(false), guard: close_guard,
        coder: coder::native_zip_coder_create_utf8(), validator_enabled: enabled,
        streams: Streams::new() });
    *output = Arc::into_raw(owner.clone()).cast();
    let modified = match file.last_modified() {
        Ok(value) => value,
        Err(error) => return result(Outcome::FileQuery(error)),
    };
    // Native pathname conversion follows evaluation of file.lastModified(), not before policy.
    let spelling = file.as_utf16();
    let capacity = spelling.len().checked_mul(3).and_then(|n| n.checked_add(1));
    let mut platform = Vec::<u8>::new();
    if capacity.is_none() || platform.try_reserve_exact(capacity.unwrap()).is_err() {
        return result(Outcome::Allocation);
    }
    platform.resize(capacity.unwrap(), 0);
    native_platform_string_encode(spelling.as_ptr(), spelling.len(), platform.as_mut_ptr().cast());
    let access = Access { context: Arc::as_ptr(&owner).cast_mut().cast(),
        enabled: owner.validator_enabled as u8, rejected };
    let open = native_zip_file_open(platform.as_ptr().cast(), modified, 1, &access);
    if open.code != 0 { return result(Outcome::Native(open, file)); }
    owner.jzfile.set(open.file);
    owner.name.set(Some(file));
    owner.total.set(native_zip_file_total(open.file));
    owner.locsig.set(native_zip_file_starts_with_loc(open.file) != 0);
    if owner.guard.open_literal(guard::Closer::Close, None).is_err() {
        return result(Outcome::Allocation);
    }
    result(Outcome::Success)
}
/// # Safety
/// owner remains live through this retain.
#[no_mangle]
pub unsafe extern "C" fn native_zip_file_owner_retain(owner: *const c_void) {
    Arc::increment_strong_count(owner.cast::<ZipFile>());
}
/// # Safety
/// Consumes a retained reference after explicit close/finalization; no hidden error handling.
#[no_mangle]
pub unsafe extern "C" fn native_zip_file_owner_release(owner: *const c_void) {
    Arc::decrement_strong_count(owner.cast::<ZipFile>());
}
/// # Safety
/// owner is live; closing partially constructed owners is permitted.
#[no_mangle]
pub unsafe extern "C" fn native_zip_file_owner_close(owner: *const c_void) -> StreamResult {
    (*owner.cast::<ZipFile>()).close()
}
/// # Safety
/// owner remains live through reporter reentry; its scheduling remains with the consumer.
#[no_mangle]
pub unsafe extern "C" fn native_zip_file_owner_finalize(owner: *const c_void) -> *mut c_void {
    let owner = &*owner.cast::<ZipFile>();
    let failure = owner.guard.warn_if_open().err()
        .map_or_else(guard::Failure::success, guard::ReportFailure::into_abi);
    if !failure.payload.is_null() { return result(Outcome::Guard(failure)); }
    let closed = owner.close();
    result(if closed.code == 0 { Outcome::Success } else { Outcome::Stream(closed) })
}
/// # Safety
/// result is live, view is writable; all returned pointers are borrowed from result.
#[no_mangle]
pub unsafe extern "C" fn native_zip_file_result_view(result: *const c_void, view: *mut View) {
    let outcome = &*result.cast::<Outcome>();
    let mut value = View { code: 0, error_number: 0, message: ptr::null(),
        path: ptr::null(), path_length: 0,
        file_failure: ptr::null(), guard_failure: ptr::null(), stream: ptr::null() };
    match outcome {
        Outcome::Success => (),
        Outcome::FilePath(error) => {
            let (code, failure) = match error {
                PathError::Null(failure) => (1, failure),
                PathError::Allocation(failure) => (2, failure),
                PathError::Initialization(failure) => (9, failure),
            };
            value.code = code; value.file_failure = failure.as_reference();
        },
        Outcome::Allocation => value.code = 2,
        Outcome::FileQuery(QueryError::Allocation(failure)) => {
            value.code = 2; value.file_failure = failure.as_reference();
        },
        Outcome::FileQuery(QueryError::FileSystem(query)) => {
            value.code = 3; value.file_failure = query.as_reference();
        },
        Outcome::Native(open, path) => {
            value.code = match open.code { 1 => 4, 2 => 5, 3 => 2, _ => 6 };
            value.error_number = open.error_number; value.message = open.message;
            value.path = path.as_utf16().as_ptr(); value.path_length = path.as_utf16().len();
        },
        Outcome::Guard(failure) => { value.code = 7; value.guard_failure = failure; },
        Outcome::Stream(stream) => { value.code = 8; value.stream = stream; },
    }
    *view = value;
}
/// # Safety
/// Consumes one unique result handle; borrowed error views must no longer be used.
#[no_mangle]
pub unsafe extern "C" fn native_zip_file_result_destroy(result: *mut c_void) {
    drop(Box::from_raw(result.cast::<Outcome>()));
}

/// # Safety
/// owner is retained and callback/context valid for this synchronous, non-unwinding invocation.
#[no_mangle]
pub unsafe extern "C" fn native_zip_file_with_monitor(owner: *const c_void, context: *mut c_void,
    action: unsafe extern "C" fn(*mut c_void) -> StreamResult) -> StreamResult {
    let owner = &*owner.cast::<ZipFile>();
    let _lock = owner.monitor.enter();
    action(context)
}
struct MetaNames(Vec<Vec<u16>>);
/// # Safety
/// owner retained for the call; output is exclusively writable. Snapshot owns its Strings.
#[no_mangle]
pub unsafe extern "C" fn native_zip_file_meta_names(owner: *const c_void,
    output: *mut *const c_void) -> StreamResult {
    *output = ptr::null();
    let owner = &*owner.cast::<ZipFile>();
    let _lock = owner.monitor.enter();
    let file = owner.jzfile.get();
    // Original native gate is jzfile==0, not ZipFile.ensureOpen/closeRequested.
    if file.is_null() { return StreamResult::error(2, b"zip file closed\0".as_ptr().cast()); }
    let capacity = native_zip_file_meta_count(file);
    let mut count = 0;
    for index in 0..capacity { if !native_zip_file_meta_name(file, index).is_null() { count += 1; } }
    if count == 0 { return StreamResult::value(0); }
    let mut names = Vec::new();
    if names.try_reserve_exact(count as usize).is_err() { return StreamResult::error(5, ptr::null()); }
    // ZIP_AddMetaName fills a contiguous prefix; metacount is allocation capacity. Preserve
    // original JarFile native counting and then first-count conversion, not a suffix filter.
    for index in 0..count {
        let name = native_zip_file_meta_name(file, index);
        let length = native_string_utf_length(name);
        let mut units = Vec::new();
        if length > i32::MAX as usize || units.try_reserve_exact(length).is_err() {
            return StreamResult::error(5, ptr::null());
        }
        units.resize(length, 0);
        let used = native_platform_string_decode(name, units.as_mut_ptr());
        units.truncate(used);
        names.push(units);
    }
    *output = Box::into_raw(Box::new(MetaNames(names))).cast();
    StreamResult::value(0)
}
/// # Safety
/// names is a live non-null snapshot.
#[no_mangle]
pub unsafe extern "C" fn native_zip_file_meta_names_count(names: *const c_void) -> usize {
    (*names.cast::<MetaNames>()).0.len()
}
/// # Safety
/// names is live, index < count; length is writable, returned characters borrow the snapshot.
#[no_mangle]
pub unsafe extern "C" fn native_zip_file_meta_names_at(names: *const c_void,
    index: usize, length: *mut usize) -> *const u16 {
    let names = &*names.cast::<MetaNames>();
    let name = &names.0[index];
    *length = name.len(); name.as_ptr()
}
/// # Safety
/// Consumes the unique non-null snapshot after all borrowed spans are no longer used.
#[no_mangle]
pub unsafe extern "C" fn native_zip_file_meta_names_release(names: *const c_void) {
    drop(Box::from_raw(names.cast_mut().cast::<MetaNames>()));
}
