// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Trace.java
// Copyright (C) 2012 The Android Open Source Project

//! The original Trace API entry points. APP images never link this implementation.
use std::ffi::c_void;
unsafe fn text<'a>(data: *const u16, length: usize, present: bool) -> Option<&'a [u16]> {
    if !present {
        None
    } else if length == 0 {
        Some(&[])
    } else {
        Some(std::slice::from_raw_parts(data, length))
    }
}
/// Original public section entry, preserving disabled/null/length ordering.
/// # Safety
/// Present input is live UTF-16 for the synchronous call.
// API: M:android.os.Trace#beginSection(String)
#[no_mangle]
pub unsafe extern "C" fn native_trace_sdk_begin_section(
    data: *const u16,
    length: usize,
    present: bool,
) -> *mut c_void {
    super::begin_section(text(data, length, present))
        .err()
        .map_or(
            std::ptr::null_mut(),
            super::CallbackFailure::into_owned_handle,
        )
}
/// Original public section end on the calling thread.
// API: M:android.os.Trace#endSection()
#[no_mangle]
pub extern "C" fn native_trace_sdk_end_section() {
    super::end_section()
}
/// Original live APP tag check.
// API: M:android.os.Trace#isEnabled()
#[no_mangle]
pub extern "C" fn native_trace_sdk_is_enabled() -> bool {
    super::is_enabled()
}
/// Original arbitrary tag check.
// API: M:android.os.Trace#isTagEnabled(long)
#[no_mangle]
pub extern "C" fn native_trace_sdk_is_tag_enabled(tag: u64) -> bool {
    super::is_tag_enabled(tag)
}
/// Original APP asynchronous begin, with no 127-unit section bound.
/// # Safety
/// Present input is live UTF-16 for the synchronous call.
// API: M:android.os.Trace#beginAsyncSection(String,int)
#[no_mangle]
pub unsafe extern "C" fn native_trace_sdk_begin_async_section(
    data: *const u16,
    length: usize,
    present: bool,
    cookie: i32,
) {
    super::begin_async_section(text(data, length, present), cookie)
}
/// Original APP asynchronous end.
/// # Safety
/// Present input is live UTF-16 for the synchronous call.
// API: M:android.os.Trace#endAsyncSection(String,int)
#[no_mangle]
pub unsafe extern "C" fn native_trace_sdk_end_async_section(
    data: *const u16,
    length: usize,
    present: bool,
    cookie: i32,
) {
    super::end_async_section(text(data, length, present), cookie)
}
/// Original long APP counter.
/// # Safety
/// Present input is live UTF-16 for the synchronous call.
// API: M:android.os.Trace#setCounter(String,long)
#[no_mangle]
pub unsafe extern "C" fn native_trace_sdk_set_counter(
    data: *const u16,
    length: usize,
    present: bool,
    value: i64,
) {
    super::set_counter(text(data, length, present), value)
}
/// Original module-lib begin.
/// # Safety
/// Present input is live UTF-16 for the synchronous call.
// API: M:android.os.Trace#traceBegin(long,String)
#[no_mangle]
pub unsafe extern "C" fn native_trace_sdk_trace_begin(
    tag: u64,
    data: *const u16,
    length: usize,
    present: bool,
) {
    super::trace_begin_utf16(tag, text(data, length, present))
}
/// Original module-lib end.
// API: M:android.os.Trace#traceEnd(long)
#[no_mangle]
pub extern "C" fn native_trace_sdk_trace_end(tag: u64) {
    super::trace_end(tag)
}
/// Original module-lib signed int counter (sign-extended at the native boundary).
/// # Safety
/// Present input is live UTF-16 for the synchronous call.
// API: M:android.os.Trace#traceCounter(long,String,int)
#[no_mangle]
pub unsafe extern "C" fn native_trace_sdk_trace_counter(
    tag: u64,
    data: *const u16,
    length: usize,
    present: bool,
    value: i32,
) {
    super::trace_counter_utf16(tag, text(data, length, present), i64::from(value))
}
/// Original module-lib asynchronous begin.
/// # Safety
/// Present input is live UTF-16 for the synchronous call.
// API: M:android.os.Trace#asyncTraceBegin(long,String,int)
#[no_mangle]
pub unsafe extern "C" fn native_trace_sdk_async_begin(
    tag: u64,
    data: *const u16,
    length: usize,
    present: bool,
    cookie: i32,
) {
    super::async_trace_begin_utf16(tag, text(data, length, present), cookie)
}
/// Original module-lib asynchronous end.
/// # Safety
/// Present input is live UTF-16 for the synchronous call.
// API: M:android.os.Trace#asyncTraceEnd(long,String,int)
#[no_mangle]
pub unsafe extern "C" fn native_trace_sdk_async_end(
    tag: u64,
    data: *const u16,
    length: usize,
    present: bool,
    cookie: i32,
) {
    super::async_trace_end_utf16(tag, text(data, length, present), cookie)
}
