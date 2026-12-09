// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/os/AndroidPrintStream.java
// Copyright (C) 2008 The Android Open Source Project

//! AndroidPrintStream override dispatch remains in its Framework owner.
use super::*;
use native_print_stream_dispatch_abi::{CallResult, Format, Output};
fn result(r: Result) -> CallResult {
    match r.kind {
        0 => CallResult::Complete,
        1 => CallResult::Bounds {
            start: r.start,
            end: r.end,
            length: r.length,
        },
        2 => CallResult::Format(r.failure),
        3 => CallResult::FormatCode(r.format_code),
        _ => unreachable!("LoggingPrintStream result contract"),
    }
}
unsafe extern "C" fn text(p: *const c_void, s: *const u16, n: usize, line: bool) -> CallResult {
    result((*p.cast::<Stream>()).text(s, n, line))
}
unsafe extern "C" fn object(
    p: *const c_void,
    o: *const c_void,
    f: Format,
    line: bool,
) -> CallResult {
    // Do not evaluate f here: LoggingPrintStream evaluates it under its original monitor.
    result((*p.cast::<Stream>()).object(o, f, line))
}
unsafe extern "C" fn close(_stream: *const c_void) -> CallResult {
    // The original LoggingPrintStream.close leaves this stream open.
    CallResult::Complete
}
unsafe extern "C" fn with_lock(p: *const c_void, context: *mut c_void,
    body: native_print_stream_dispatch_abi::LockedBody) {
    let _monitor = (*p.cast::<Stream>()).monitor.enter();
    body(context);
}
// API: M:java.io.PrintStream#write(byte[],int,int)
unsafe extern "C" fn bytes(p: *const c_void, input: *const u8, length: usize,
    offset: i32, count: i32) -> native_print_stream_abi::WriteResult {
    (*p.cast::<Stream>()).bytes(input, length, offset, count)
}
// API: M:java.io.PrintStream#flush()
unsafe extern "C" fn flush(p: *const c_void) -> native_print_stream_abi::WriteResult {
    let stream = &*p.cast::<Stream>();
    let _monitor = stream.monitor.enter();
    completed_write(stream.flush(true))
}
// API: M:java.lang.System#setOut(java.io.PrintStream), M:java.lang.System#setErr(java.io.PrintStream)
unsafe extern "C" fn release(stream: *const c_void) {
    drop(unsafe { Arc::from_raw(stream.cast::<Stream>()) });
}

pub(super) fn output(stream: Arc<Stream>) -> Output {
    Output {
        context: Arc::into_raw(stream).cast(),
        release,
        text,
        object,
        close,
        with_lock,
        bytes,
        flush,
    }
}
