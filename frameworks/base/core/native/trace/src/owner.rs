// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/Trace.java
//   Copyright (C) 2012 The Android Open Source Project
// frameworks/base/core/jni/android_os_Trace.cpp
//   Copyright (C) 2012 The Android Open Source Project

//! frameworks/base/core/java/android/os/Trace.java, complete static class.
//! No reference fields or GC dependencies. sZygoteDebugFlags belongs only to Frame.
//! sEnabledTags/NOT_READY existed solely for Java reflection and never influenced
//! tracing; that VM compatibility field is deleted rather than made a second cache.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
use native_handler_runtime::CallbackFailure;
use native_trace_client::{
    async_trace_begin_utf16, async_trace_end_utf16, is_tag_enabled, trace_begin_enabled_utf16,
    trace_begin_utf16, trace_counter_utf16, trace_end, TRACE_TAG_APP,
};
use std::sync::atomic::{AtomicI32, Ordering};
mod sdk_owner;
/// Original Handler/Runnable custom trace-name interface.
pub mod trace_name_supplier;
/// Original public name bound, measured in UTF-16 code units.
pub const MAX_SECTION_NAME_LEN: usize = 127;
static ZYGOTE_DEBUG_FLAGS: AtomicI32 = AtomicI32::new(0);
extern "C" {
    fn native_trace_set_app_tracing_allowed(allowed: bool);
    fn native_trace_set_tracing_enabled(enabled: bool);
}
/// Original Android S+ call: ignores allowed and refreshes libcutils tags.
pub fn set_app_tracing_allowed(allowed: bool) {
    unsafe { native_trace_set_app_tracing_allowed(allowed) }
}
/// Native call precedes publishing the original per-process debug flags.
pub fn set_tracing_enabled(enabled: bool, debug_flags: i32) {
    unsafe { native_trace_set_tracing_enabled(enabled) }
    ZYGOTE_DEBUG_FLAGS.store(debug_flags, Ordering::Relaxed);
}
/// Original isEnabled checks the current APP bit, never a Rust snapshot.
pub fn is_enabled() -> bool {
    is_tag_enabled(TRACE_TAG_APP)
}
/// Only an enabled APP trace evaluates sectionName.length and its 127-unit limit.
pub fn begin_section(name: Option<&[u16]>) -> Result<(), CallbackFailure> {
    if is_enabled() {
        let name = name.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if name.len() > MAX_SECTION_NAME_LEN {
            return Err(native_throwable_sdk::illegal_argument_message(Some(&[
                115, 101, 99, 116, 105, 111, 110, 78, 97, 109, 101, 32, 105, 115, 32, 116, 111,
                111, 32, 108, 111, 110, 103,
            ])));
        }
        trace_begin_enabled_utf16(TRACE_TAG_APP, Some(name));
    }
    Ok(())
}
/// Original matching synchronous end.
pub fn end_section() {
    trace_end(TRACE_TAG_APP)
}
/// No beginSection length check is applied to asynchronous names.
pub fn begin_async_section(name: Option<&[u16]>, cookie: i32) {
    async_trace_begin_utf16(TRACE_TAG_APP, name, cookie);
}
/// Original independent live tag check.
pub fn end_async_section(name: Option<&[u16]>, cookie: i32) {
    async_trace_end_utf16(TRACE_TAG_APP, name, cookie);
}
/// Public counter keeps its full signed long; hidden traceCounter accepts int.
pub fn set_counter(name: Option<&[u16]>, value: i64) {
    trace_counter_utf16(TRACE_TAG_APP, name, value);
}
