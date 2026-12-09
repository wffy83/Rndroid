/* Copyright (C) 2008 The Android Open Source Project
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy at http://www.apache.org/licenses/LICENSE-2.0
 * Unless required by applicable law or agreed to in writing, software distributed under the
 * License is distributed on an "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND.
 * See the License for the specific language governing permissions and limitations.
 */
//! Original android/app/ApplicationErrorReport.java static nested CrashInfo.
//! Its diagnostics constructor borrows the original Throwable and existing Writer owners;
//! receiver selection and Context-dependent parent report members remain in the parent crate.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_application_error_report_crash_info;
#[cfg(not(native_framework_libcore))]
extern crate native_fast_print_writer;

use native_utf16::EncodeUtf16 as _;
pub use crate::native_fast_print_writer::CallResult;
pub use native_throwable_print_abi::BorrowedException;
use crate::native_fast_print_writer::{FastPrintWriter, FormatCode};
use crate::native_fast_print_writer::StringWriter;
use std::ffi::c_void;

/// The constructor-produced portion of the original nine-field report (crashTag stays null).
/// Holding table (every String is owned UTF-16 and retires with this report):
/// - handler / owned / selected original default handler name / report drop.
/// - class / owned / selected original Throwable class / report drop.
/// - message / owned nullable / sanitized original detail message / report drop.
/// - file / owned nullable / selected original frame file / report drop.
/// - frame_class / owned / selected original frame owner / report drop.
/// - method / owned / selected original frame method / report drop.
/// - stack / owned / original printed and sanitized stack / report drop.
pub struct CrashInfo {
    pub handler: Vec<u16>,
    pub class: Vec<u16>,
    pub message: Option<Vec<u16>>,
    pub file: Option<Vec<u16>>,
    pub frame_class: Vec<u16>,
    pub method: Vec<u16>,
    pub line: i32,
    pub stack: Vec<u16>,
}
fn unknown() -> Vec<u16> { "unknown".to_utf16_vec() }
fn unavailable() -> CallResult { CallResult::FormatCode(FormatCode::UnsupportedReadout) }
// Preserve the shared C-layout CallResult without allocating a replacement error wrapper.
#[allow(clippy::result_large_err)]
unsafe fn trace_info(trace: *const c_void) -> Result<native_thread_abi::TraceInfo, CallResult> {
    if trace.is_null() { return Err(unavailable()); }
    let info = native_thread_abi::native_stack_trace_info(trace);
    if info.error != 0 { return Err(unavailable()); }
    Ok(info)
}
// Captured Native strings, not reconstructed Java class/source metadata. Missing symbols
// are legitimate unwinder data; malformed nonempty Native UTF-8 is not silently replaced.
// Keep the same CallResult transport used by the enclosing original Throwable printer.
#[allow(clippy::result_large_err)]
unsafe fn frame_text(bytes: *const u8, length: usize) -> Result<Vec<u16>, CallResult> {
    if length == 0 { return Ok(unknown()); }
    if bytes.is_null() { return Err(CallResult::FormatCode(FormatCode::InvalidNativeText)); }
    Ok(std::str::from_utf8(std::slice::from_raw_parts(bytes, length))
        .map_err(|_| CallResult::FormatCode(FormatCode::InvalidNativeText))?.to_utf16_vec())
}

// Original sanitizeString: UTF-16 length/substrings, not UTF-8 bytes or Unicode scalar count.
fn sanitize(text: &[u16]) -> Vec<u16> {
    const HALF: usize = 10 * 1024;
    if text.len() > HALF * 2 {
        let omitted = text.len() - HALF * 2;
        let replacement: Vec<u16> = format!("\n[TRUNCATED {omitted} CHARS]\n").to_utf16_vec();
        // AOSP creates a new bounded StringBuilder here. Truncating the input Vec in place
        // would keep its potentially enormous original allocation alive with the report.
        let mut result = Vec::with_capacity(HALF * 2 + replacement.len());
        result.extend_from_slice(&text[..HALF]);
        result.extend_from_slice(&replacement);
        result.extend_from_slice(&text[text.len() - HALF..]);
        return result;
    }
    text.to_vec()
}
impl CrashInfo {
    /// Original CrashInfo(Throwable): print into FastPrintWriter(StringWriter,false,256),
    /// explicitly flush, then read the diagnostics. Reads Thread's CURRENT default handler after
    /// cause traversal, not a caller-selected callback, earlier dispatch or argument snapshot.
    ///
    /// # Safety
    /// The same original exception lease retains its complete immutable cause chain through
    /// this call. Printers/getters cannot unwind or retain the borrowed target. No custom
    /// mutable getters are approximated by snapshots, and no frame is captured here.
    // Return the shared owned printing failure unchanged; boxing adds error-path allocation.
    #[allow(clippy::result_large_err)]
    pub unsafe fn from_exception(exception: BorrowedException) -> Result<Self, CallResult> {
        let string = StringWriter::new().ok_or(CallResult::FormatCode(FormatCode::Allocation))?;
        let writer = FastPrintWriter::new(&string, false, 256)?;
        if exception.context.is_null() { return Err(unavailable()); }
        let print_stack = exception.operations.print_stack.ok_or_else(unavailable)?;
        let result = print_stack(exception.context, &writer.target());
        if !matches!(result, CallResult::Complete) { return Err(result); }
        let result = writer.flush();
        if !matches!(result, CallResult::Complete) { return Err(result); }
        let snapshot = string.snapshot().ok_or(CallResult::FormatCode(FormatCode::Allocation))?;
        let stack = sanitize(snapshot.as_ref());
        drop(snapshot);
        let mut root = exception;
        let mut current = exception;
        let initial = exception.root().ok_or_else(unavailable)?;
        let description = initial.description.as_ref().filter(|value| value.code() == 0)
            .ok_or_else(unavailable)?;
        let mut message = description.message();
        while current.cause().map_err(CallResult::FormatCode)?.is_some() {
            // AOSP invokes getCause separately for the loop condition and assignment.
            current = current.cause().map_err(CallResult::FormatCode)?.ok_or_else(unavailable)?;
            let view = current.root().ok_or_else(unavailable)?;
            // Original rootTr is the last cause WITH a frame, not simply the deepest cause.
            if !view.stack_trace_empty && trace_info(view.trace)?.count != 0 { root = current; }
            let description = view.description.as_ref().filter(|value| value.code() == 0)
                .ok_or_else(unavailable)?;
            if description.message().map_or(false, |message| !message.is_empty()) {
                message = description.message();
            }
        }
        let handler = native_thread_client::default_uncaught_handler_name().unwrap_or_else(unknown);
        let root = root.root().ok_or_else(unavailable)?;
        let class = root.description.as_ref().and_then(|value| value.class_name())
            .ok_or_else(unavailable)?.to_utf16_vec();
        let (file, frame_class, method, line) = if !root.stack_trace_empty
            && trace_info(root.trace)?.count != 0 {
            let mut first = std::mem::MaybeUninit::<native_thread_abi::TraceFrame>::uninit();
            if !native_thread_abi::native_stack_trace_frame(root.trace, 0, first.as_mut_ptr()) {
                return Err(unavailable());
            }
            let first = first.assume_init();
            // Retain the first recorded Native frame, not an invented Java throw location.
            // The existing Parcel's owner/method slots carry the actual module and symbol.
            // This unwinder supplies no source file/line: null and the Native marker (-2).
            (None, frame_text(first.map, first.map_length)?,
                frame_text(first.function, first.function_length)?, -2)
        } else {
            (Some(unknown()), unknown(), unknown(), 0)
        };
        Ok(Self {
            handler, class,
            message: message.map(sanitize),
            file, frame_class, method, line, stack,
        })
    }

    /// Reports an opaque native Thread failure through the original crash ingress.
    /// # Safety
    /// The source error lease and its original operations remain valid until return.
    #[allow(clippy::result_large_err)]
    pub unsafe fn from_native_uncaught(failure: &native_thread_abi::UncaughtFailure, message: Option<&[u16]>)
        -> Result<Self, CallResult> {
        let string = StringWriter::new().ok_or(CallResult::FormatCode(FormatCode::Allocation))?;
        let writer = FastPrintWriter::new(&string, false, 256)?;
        let target = writer.target();
        let heading = "Native callback failure\n".to_utf16_vec();
        let output = (target.text)(target.receiver, heading.as_ptr(), heading.len());
        if !matches!(output, CallResult::Complete) { return Err(output); }
        if let Some(message) = message {
            let output = (target.text)(target.receiver, message.as_ptr(), message.len());
            if !matches!(output, CallResult::Complete) { return Err(output); }
            let newline = [u16::from(b'\n')];
            let output = (target.text)(target.receiver, newline.as_ptr(), newline.len());
            if !matches!(output, CallResult::Complete) { return Err(output); }
        }
        if let Some(print) = failure.print_stack {
            let output = print(failure.error.payload, &target);
            if !matches!(output, CallResult::Complete | CallResult::FormatCode(FormatCode::UnsupportedReadout)) {
                return Err(output);
            }
        }
        let output = writer.flush();
        if !matches!(output, CallResult::Complete) { return Err(output); }
        let snapshot = string.snapshot().ok_or(CallResult::FormatCode(FormatCode::Allocation))?;
        Ok(Self {
            handler: native_thread_client::default_uncaught_handler_name().unwrap_or_else(unknown),
            class: "Native callback failure".to_utf16_vec(),
            message: message.map(sanitize),
            file: None,
            frame_class: unknown(),
            method: unknown(),
            line: -2,
            stack: sanitize(snapshot.as_ref()),
        })
    }
}

impl CrashInfo {
    /// Native WTF diagnostic facet. The actual Log capture and its flat diagnostic cause
    /// are borrowed from the same retained report; no Java root/Class or new capture is made.
    /// Canonical Throwable callers keep from_exception and its original cause graph.
    /// # Safety
    /// Both immutable captures/descriptions and the actual canonical renderer remain owned
    /// through RETURN. The cause is flat, without an undisclosed cause/suppressed graph.
    #[allow(clippy::result_large_err)]
    pub unsafe fn from_native(description: &native_throwable_text_abi::Description,
        trace: *const c_void, cause: &native_throwable_text_abi::Description,
        cause_trace: *const c_void,
        render: unsafe fn(&native_throwable_text_abi::Description, *const c_void,
            &native_throwable_print_abi::PrintStreamOrWriter) -> CallResult)
        -> Result<Self, CallResult> {
        if description.code() != 0 || cause.code() != 0 { return Err(unavailable()); }
        let string = StringWriter::new().ok_or(CallResult::FormatCode(FormatCode::Allocation))?;
        let writer = FastPrintWriter::new(&string, false, 256)?;
        let target = writer.target();
        match print_native_diagnostic(description, trace, cause, cause_trace, render, &target) {
            CallResult::Complete => {}, failure => return Err(failure),
        }
        match writer.flush() { CallResult::Complete => {}, failure => return Err(failure) }
        let snapshot = string.snapshot().ok_or(CallResult::FormatCode(FormatCode::Allocation))?;
        let stack = sanitize(snapshot.as_ref());
        drop(snapshot);
        // Original last cause with a frame selects the reported throw location.
        let (selected, selected_trace) = if trace_info(cause_trace)?.count != 0 {
            (cause, cause_trace)
        } else { (description, trace) };
        let message = cause.message().filter(|value| !value.is_empty()).or(description.message());
        let handler = native_thread_client::default_uncaught_handler_name().unwrap_or_else(unknown);
        let class = selected.class_name().ok_or_else(unavailable)?.to_utf16_vec();
        let (file, frame_class, method, line) = if trace_info(selected_trace)?.count != 0 {
            let mut frame = std::mem::MaybeUninit::<native_thread_abi::TraceFrame>::uninit();
            if !native_thread_abi::native_stack_trace_frame(selected_trace, 0, frame.as_mut_ptr()) {
                return Err(unavailable());
            }
            let frame = frame.assume_init();
            (None, frame_text(frame.map, frame.map_length)?,
                frame_text(frame.function, frame.function_length)?, -2)
        } else { (Some(unknown()), unknown(), unknown(), 0) };
        Ok(Self { handler, class, message: message.map(sanitize), file, frame_class, method, line, stack })
    }
}


/// Finite Native WTF report/cause glue; all frame rendering stays with the canonical Core
/// printer. Both real captures are printed in full, without inventing a Throwable graph.
/// # Safety
/// The same flat immutable descriptions, captures, canonical renderer and synchronous
/// target are retained through RETURN. No hidden cause/suppressed state is admitted.
#[allow(clippy::result_large_err)]
pub unsafe fn print_native_diagnostic(description: &native_throwable_text_abi::Description,
    trace: *const c_void, cause: &native_throwable_text_abi::Description,
    cause_trace: *const c_void,
    render: unsafe fn(&native_throwable_text_abi::Description, *const c_void,
        &native_throwable_print_abi::PrintStreamOrWriter) -> CallResult,
    target: &native_throwable_print_abi::PrintStreamOrWriter) -> CallResult {
    match render(description, trace, target) {
        CallResult::Complete => {}, failure => return failure,
    }
    let caption = "Caused by: ".to_utf16_vec();
    match (target.text)(target.receiver, caption.as_ptr(), caption.len()) {
        CallResult::Complete => {}, failure => return failure,
    }
    render(cause, cause_trace, target)
}
