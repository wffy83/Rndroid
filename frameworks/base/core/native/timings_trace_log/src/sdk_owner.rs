// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/TimingsTraceLog.java
// Copyright (C) 2016 The Android Open Source Project

//! Actual Android API calls on the same Framework TimingsTraceLog receiver.
use crate::native_timings_trace_log::{SharedUtf16, TimingsTraceLog};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};
struct Instance(TimingsTraceLog);
// API: C:android.util.TimingsTraceLog#<init>(java.lang.String,long)
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Instance>());
}
// API: C:android.util.TimingsTraceLog#<init>(java.lang.String,long)
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Instance>()));
}
unsafe fn text(
    data: *const u16,
    length: usize,
    present: bool,
) -> Result<Option<SharedUtf16>, CallbackFailure> {
    if !present {
        return Ok(None);
    }
    let mut units = Vec::new();
    units
        .try_reserve_exact(length)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    if length != 0 {
        units.extend_from_slice(std::slice::from_raw_parts(data, length));
    }
    Ok(Some(Arc::new(units)))
}
unsafe fn original<'a>(data: *const c_void) -> Result<&'a TimingsTraceLog, CallbackFailure> {
    data.cast::<Instance>()
        .as_ref()
        .map(|value| &value.0)
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
}
/// Original constructor, with nullable and arbitrary UTF-16 tag values.
/// # Safety
/// Present nonempty spans are readable; output is writable and initialized only on success.
// API: C:android.util.TimingsTraceLog#<init>(java.lang.String,long)
#[no_mangle]
pub unsafe extern "C" fn native_timings_trace_log_sdk_new(
    tag: *const u16,
    length: usize,
    present: bool,
    trace_tag: u64,
    output: *mut Reference,
) -> *mut c_void {
    let result = (|| {
        let value = TimingsTraceLog::new(text(tag, length, present)?, trace_tag)?;
        output.write(unsafe { Reference::from_raw_parts(
            Arc::into_raw(Arc::new(Instance(value))).cast(),
            retain,
            release,
        ) });
        Ok::<_, CallbackFailure>(())
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original traceBegin on the same live receiver and actual creating logical Thread.
/// # Safety
/// Nonnull instance is owner-issued/live; a present nonempty name span is readable until return.
// API: M:android.util.TimingsTraceLog#traceBegin(java.lang.String)
#[no_mangle]
pub unsafe extern "C" fn native_timings_trace_log_sdk_trace_begin(
    instance: *const c_void,
    name: *const u16,
    length: usize,
    present: bool,
) -> *mut c_void {
    let result = (|| original(instance)?.trace_begin(text(name, length, present)?))();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original explicit traceEnd; no owner or array lock spans its virtual/logging work.
/// # Safety
/// A nonnull instance borrows the live original owner-issued reference through return.
// API: M:android.util.TimingsTraceLog#traceEnd()
#[no_mangle]
pub unsafe extern "C" fn native_timings_trace_log_sdk_trace_end(
    instance: *const c_void,
) -> *mut c_void {
    original(instance)
        .and_then(TimingsTraceLog::trace_end)
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
