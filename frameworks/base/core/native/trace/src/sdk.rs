// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/Trace.java
//   Copyright (C) 2012 The Android Open Source Project

//! Stateless public/module-lib android.os.Trace API client of the one Frame implementation.
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
extern "C" {
    fn native_trace_sdk_begin_section(
        data: *const u16,
        length: usize,
        present: bool,
    ) -> *mut c_void;
    fn native_trace_sdk_end_section();
    fn native_trace_sdk_is_enabled() -> bool;
    fn native_trace_sdk_is_tag_enabled(tag: u64) -> bool;
    fn native_trace_sdk_begin_async_section(
        data: *const u16,
        length: usize,
        present: bool,
        cookie: i32,
    );
    fn native_trace_sdk_end_async_section(
        data: *const u16,
        length: usize,
        present: bool,
        cookie: i32,
    );
    fn native_trace_sdk_set_counter(data: *const u16, length: usize, present: bool, value: i64);
    fn native_trace_sdk_trace_begin(tag: u64, data: *const u16, length: usize, present: bool);
    fn native_trace_sdk_trace_end(tag: u64);
    fn native_trace_sdk_trace_counter(
        tag: u64,
        data: *const u16,
        length: usize,
        present: bool,
        value: i32,
    );
    fn native_trace_sdk_async_begin(
        tag: u64,
        data: *const u16,
        length: usize,
        present: bool,
        cookie: i32,
    );
    fn native_trace_sdk_async_end(
        tag: u64,
        data: *const u16,
        length: usize,
        present: bool,
        cookie: i32,
    );
}
fn span(value: Option<&[u16]>) -> (*const u16, usize, bool) {
    value.map_or((std::ptr::null(), 0, false), |v| {
        (v.as_ptr(), v.len(), true)
    })
}
/// Original APP bit, checked by the shared tracing owner each time.
pub fn is_enabled() -> bool {
    unsafe { native_trace_sdk_is_enabled() }
}
/// Original module-lib tag check.
pub fn is_tag_enabled(tag: u64) -> bool {
    unsafe { native_trace_sdk_is_tag_enabled(tag) }
}
/// Original section null/length failure is transferred once from Frame.
pub fn begin_section(name: Option<&[u16]>) -> Result<(), CallbackFailure> {
    let (data, length, present) = span(name);
    let failure = unsafe { native_trace_sdk_begin_section(data, length, present) };
    if failure.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}
/// Original synchronous end, on the same current thread.
pub fn end_section() {
    unsafe { native_trace_sdk_end_section() }
}
/// Original asynchronous APP begin.
pub fn begin_async_section(name: Option<&[u16]>, cookie: i32) {
    let (data, length, present) = span(name);
    unsafe { native_trace_sdk_begin_async_section(data, length, present, cookie) }
}
/// Original asynchronous APP end.
pub fn end_async_section(name: Option<&[u16]>, cookie: i32) {
    let (data, length, present) = span(name);
    unsafe { native_trace_sdk_end_async_section(data, length, present, cookie) }
}
/// Original signed-long APP counter.
pub fn set_counter(name: Option<&[u16]>, value: i64) {
    let (data, length, present) = span(name);
    unsafe { native_trace_sdk_set_counter(data, length, present, value) }
}
/// Original module-lib begin; its JNI string bound is distinct from beginSection.
pub fn trace_begin(tag: u64, name: Option<&[u16]>) {
    let (data, length, present) = span(name);
    unsafe { native_trace_sdk_trace_begin(tag, data, length, present) }
}
/// Original module-lib end.
pub fn trace_end(tag: u64) {
    unsafe { native_trace_sdk_trace_end(tag) }
}
/// Original signed-int module-lib counter.
pub fn trace_counter(tag: u64, name: Option<&[u16]>, value: i32) {
    let (data, length, present) = span(name);
    unsafe { native_trace_sdk_trace_counter(tag, data, length, present, value) }
}
/// Original module-lib asynchronous begin.
pub fn async_trace_begin(tag: u64, name: Option<&[u16]>, cookie: i32) {
    let (data, length, present) = span(name);
    unsafe { native_trace_sdk_async_begin(tag, data, length, present, cookie) }
}
/// Original module-lib asynchronous end.
pub fn async_trace_end(tag: u64, name: Option<&[u16]>, cookie: i32) {
    let (data, length, present) = span(name);
    unsafe { native_trace_sdk_async_end(tag, data, length, present, cookie) }
}
