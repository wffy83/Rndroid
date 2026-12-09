// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original FastPrintWriter's Writer and OutputStream branches. CrashInfo keeps
//! the StringWriter path; the byte branch uses the shared CharsetEncoder owner.
//! StringWriter cannot throw IOException, so this path has no I/O catch/error-flag transition.
//! Allocation/formatter failures remain unchecked failures, not swallowed I/O errors.
#![allow(missing_docs)]
use native_monitor_client::Monitor;
use crate::native_properties_abi as properties;
use super::StringWriter;
use native_throwable_print_abi as p;
use std::{cell::UnsafeCell, ffi::c_void, ptr};
struct State {
    buffer: Vec<u16>,
    position: usize,
}
struct Writer<'a> {
    // Throwable synchronizes on the PrintWriter itself; PrintWriter/FPW operations use
    // Writer.lock (the original DummyWriter object). They are distinct reentrant monitors.
    object_monitor: Monitor,
    writer_monitor: Monitor,
    state: UnsafeCell<State>,
    sink: &'a StringWriter,
    auto_flush: bool,
    separator: properties::Value,
}
impl Drop for Writer<'_> {
    fn drop(&mut self) {
        let value = std::mem::replace(
            &mut self.separator,
            properties::Value {
                units: ptr::null(),
                length: 0,
                reference: ptr::null(),
            },
        );
        unsafe {
            properties::native_properties_value_release(value);
        }
    }
}
impl Writer<'_> {
    // Caller owns writer_monitor. The concrete StringWriter cannot call back into this
    // object; no mutable State reference spans arbitrary user code/formatting.
    unsafe fn flush_locked(&self) -> p::CallResult {
        let state = &mut *self.state.get();
        if state.position > 0 {
            if !self.sink.write_units(&state.buffer[..state.position]) {
                return p::CallResult::FormatCode(p::FormatCode::Allocation);
            }
            // Original StringWriter.flush is a no-op. Reset only after write succeeded.
            state.position = 0;
        }
        p::CallResult::Complete
    }
    unsafe fn append_locked(&self, units: &[u16]) -> p::CallResult {
        let limit = (*self.state.get()).buffer.len();
        // Original recursion divides LONG inputs into BUFFER_LEN chunks, not the remaining
        // free space. Equality fills the buffer without flushing it.
        for chunk in units.chunks(limit) {
            if (*self.state.get()).position + chunk.len() > limit {
                let result = self.flush_locked();
                if !matches!(result, p::CallResult::Complete) {
                    return result;
                }
            }
            let state = &mut *self.state.get();
            state.buffer[state.position..state.position + chunk.len()].copy_from_slice(chunk);
            state.position += chunk.len();
        }
        p::CallResult::Complete
    }
}
/// # Safety
/// sink is a live StringWriter borrowed until release; length is positive and <= i32::MAX.
unsafe fn native_fast_print_writer_create(
    sink: &StringWriter,
    auto_flush: bool,
    length: usize,
) -> *mut c_void {
    assert!(length > 0 && length <= i32::MAX as usize);
    let mut buffer = Vec::new();
    if buffer.try_reserve_exact(length).is_err() {
        return ptr::null_mut();
    }
    buffer.resize(length, 0);
    let separator = crate::native_system_property_object_abi::native_system_line_separator();
    Box::into_raw(Box::new(Writer {
        object_monitor: Monitor::new(),
        writer_monitor: Monitor::new(),
        state: UnsafeCell::new(State {
            buffer,
            position: 0,
        }),
        sink,
        auto_flush,
        separator,
    }))
    .cast()
}
// API: M:android.util.Log#getStackTraceString(Throwable)
unsafe extern "C" fn with_lock(
    raw: *const c_void,
    context: *mut c_void,
    body: p::LockedBody,
) -> p::CallResult {
    let _monitor = (*raw.cast::<Writer<'_>>()).object_monitor.enter();
    body(context);
    p::CallResult::Complete
}
// API: M:android.util.Log#getStackTraceString(Throwable)
unsafe extern "C" fn text(raw: *const c_void, units: *const u16, length: usize) -> p::CallResult {
    let writer = &*raw.cast::<Writer<'_>>();
    let _monitor = writer.writer_monitor.enter();
    let units = if units.is_null() {
        &[110u16, 117, 108, 108][..]
    } else {
        std::slice::from_raw_parts(units, length)
    };
    let result = writer.append_locked(units);
    if !matches!(result, p::CallResult::Complete) {
        return result;
    }
    // System.lineSeparator is captured at construction, not a mutable property lookup.
    // A null cached value fails at println AFTER print(String), just like mSeparator.length.
    if writer.separator.reference.is_null() {
        return p::CallResult::NullReceiver;
    }
    let separator = std::slice::from_raw_parts(writer.separator.units, writer.separator.length);
    let result = writer.append_locked(separator);
    if !matches!(result, p::CallResult::Complete) {
        return result;
    }
    if writer.auto_flush {
        writer.flush_locked()
    } else {
        p::CallResult::Complete
    }
}
// API: M:android.util.Log#getStackTraceString(Throwable)
unsafe extern "C" fn object(
    raw: *const c_void,
    value: *const c_void,
    format: p::Format,
) -> p::CallResult {
    struct Lease(p::Text);
    impl Drop for Lease {
        fn drop(&mut self) {
            if let Some(release) = self.0.release {
                unsafe {
                    release(self.0.context);
                }
            }
        }
    }
    // PrintWriter.println(Object): String.valueOf BEFORE Writer.lock. Throwable's outer
    // PrintWriter monitor, when used, remains held and supports real formatter reentry.
    let formatted = format(value);
    let lease = Lease(formatted.text);
    if !formatted.failure.payload.is_null() {
        return p::CallResult::Format(formatted.failure);
    }
    if formatted.code != p::FormatCode::Complete {
        return p::CallResult::FormatCode(formatted.code);
    }
    text(raw, lease.0.units, lease.0.length)
}
/// # Safety
/// raw remains live for every synchronous operation on the returned borrowed target.
unsafe fn native_fast_print_writer_target(raw: *mut c_void) -> p::PrintStreamOrWriter {
    p::PrintStreamOrWriter {
        receiver: raw,
        with_lock,
        object,
        text,
    }
}
/// # Safety
/// Borrow a live writer; StringWriter's additional flush is a no-op, including when empty.
unsafe fn native_fast_print_writer_flush(raw: *mut c_void) -> p::CallResult {
    let writer = &*raw.cast::<Writer<'_>>();
    let _monitor = writer.writer_monitor.enter();
    writer.flush_locked()
}
/// # Safety
/// Consume one writer after all target calls finish. No implicit flush on error/Native drop.
unsafe fn native_fast_print_writer_release(raw: *mut c_void) {
    drop(Box::from_raw(raw.cast::<Writer<'_>>()));
}

/// Host tooling's original concrete StringWriter borrow; no device owner is copied.
/// - raw / member / resident buffer and private locks / wrapper drop.
/// - writer / borrow / same live StringWriter / wrapper lifetime.
pub struct FastPrintWriter<'a> {
    raw: *mut c_void,
    _writer: std::marker::PhantomData<&'a StringWriter>,
}
impl<'a> FastPrintWriter<'a> {
    #[allow(clippy::result_large_err)]
    pub fn new(
        writer: &'a StringWriter,
        auto_flush: bool,
        length: usize,
    ) -> Result<Self, p::CallResult> {
        let raw = unsafe { native_fast_print_writer_create(writer, auto_flush, length) };
        if raw.is_null() {
            Err(p::CallResult::FormatCode(p::FormatCode::Allocation))
        } else {
            Ok(Self {
                raw,
                _writer: std::marker::PhantomData,
            })
        }
    }
    /// # Safety
    /// Borrow synchronously while this writer remains live and immobile.
    pub unsafe fn target(&self) -> p::PrintStreamOrWriter {
        native_fast_print_writer_target(self.raw)
    }
    pub fn flush(&self) -> p::CallResult {
        unsafe { native_fast_print_writer_flush(self.raw) }
    }
}
impl Drop for FastPrintWriter<'_> {
    fn drop(&mut self) {
        unsafe {
            native_fast_print_writer_release(self.raw);
        }
    }
}
