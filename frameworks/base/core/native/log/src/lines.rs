// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Log.printlns and ImmediateLogWriter: shared by Log overloads and FastPrintWriter errors.
//! No stacktrace-to-String or FastPrintWriter dependency; original output stays in liblog.

#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_log_lines;
#[cfg(not(native_framework_libcore))]
extern crate native_line_break_buffered_writer;

use native_utf16::EncodeUtf16 as _;

/// # Safety
/// The caller retains the exception and its original cause chain and callbacks for this call.
#[allow(clippy::result_large_err)]
pub unsafe fn write_exception_utf16(
    buffer: i32,
    priority: i32,
    tag: &[u16],
    text: &[u16],
    exception: native_throwable_print_abi::BorrowedException,
) -> Result<i32, native_throwable_print_abi::CallResult> {
    printlns(buffer, priority, Some(tag), Some(text), Some(exception))
}

/// Original Log.printlns, including nullable tag/message, shared writer, cause suppression,
/// DeadSystem substitution and final flush. A thrown print/write stops at its original prefix.
/// # Safety
/// A supplied Throwable's owner retains its immutable cause chain and callbacks through return.
#[allow(clippy::result_large_err)]
pub unsafe fn printlns(
    buffer: i32,
    priority: i32,
    tag: Option<&[u16]>,
    text: Option<&[u16]>,
    exception: Option<native_throwable_print_abi::BorrowedException>,
) -> Result<i32, native_throwable_print_abi::CallResult> {
    use native_throwable_print_abi::{CallResult, FormatCode};
    printlns_body(buffer, priority, tag, text, |writer| {
        if let Some(exception) = exception {
            let mut current = Some(exception);
            while let Some(cause) = current {
                if cause.context.is_null() {
                    return Err(CallResult::FormatCode(FormatCode::UnsupportedReadout));
                }
                if cause.operations.unknown_host {
                    break;
                }
                if cause.operations.dead_system {
                    writer.write(&"DeadSystemException: The system died; earlier logs will point to the root cause".to_utf16_vec())
                    .map_err(native_throwable_sdk::print_completion_from_callback_failure)?;
                    writer
                        .newline()
                        .map_err(native_throwable_sdk::print_completion_from_callback_failure)?;
                    break;
                }
                current = cause.cause().map_err(CallResult::FormatCode)?;
            }
            if current.is_none() {
                let print = exception
                    .operations
                    .print_stack
                    .ok_or(CallResult::FormatCode(FormatCode::UnsupportedReadout))?;
                complete(print(exception.context, &writer.target()))?;
            }
        }
        Ok(())
    })
}

/// The canonical same-platform native renderer; no Class/readout requirement is implied.
pub type NativePrinter = unsafe fn(
    &native_throwable_text_abi::Description,
    *const std::ffi::c_void,
    &native_throwable_print_abi::PrintStreamOrWriter,
) -> native_throwable_print_abi::CallResult;

/// Prints a known flat Native diagnostic at the original Throwable-print point. It shares
/// message/newline/buffering/flush with printlns; this finite input has no UnknownHost or
/// DeadSystem cause graph to classify. Canonical errors continue through printlns unchanged.
/// # Safety
/// The actual immutable description/trace and renderer remain owned through RETURN; no
/// unknown or hidden cause graph is admitted and the function reference is the Core renderer.
#[allow(clippy::result_large_err)]
pub unsafe fn printlns_native(
    buffer: i32,
    priority: i32,
    tag: Option<&[u16]>,
    text: Option<&[u16]>,
    description: &native_throwable_text_abi::Description,
    trace: *const std::ffi::c_void,
    render: NativePrinter,
) -> Result<i32, native_throwable_print_abi::CallResult> {
    printlns_native_with(buffer, priority, tag, text, |target| {
        render(description, trace, target)
    })
}

/// The same Native diagnostic output path for the default reporter's finite Log/cause pair.
/// # Safety
/// print uses only actual retained Native diagnostics; its target is borrowed synchronously
/// and may not escape. No data/field loan is held across this original print callback.
#[allow(clippy::result_large_err)]
pub unsafe fn printlns_native_with(
    buffer: i32,
    priority: i32,
    tag: Option<&[u16]>,
    text: Option<&[u16]>,
    print: impl FnOnce(
        &native_throwable_print_abi::PrintStreamOrWriter,
    ) -> native_throwable_print_abi::CallResult,
) -> Result<i32, native_throwable_print_abi::CallResult> {
    printlns_body(buffer, priority, tag, text, |writer| {
        complete(print(&writer.target()))
    })
}

fn complete(
    result: native_throwable_print_abi::CallResult,
) -> Result<(), native_throwable_print_abi::CallResult> {
    match result {
        native_throwable_print_abi::CallResult::Complete => Ok(()),
        failure => Err(failure),
    }
}
#[allow(clippy::result_large_err)]
fn printlns_body(
    buffer: i32,
    priority: i32,
    tag: Option<&[u16]>,
    text: Option<&[u16]>,
    print: impl FnOnce(
        &crate::native_line_break_buffered_writer::Writer<'_>,
    ) -> Result<(), native_throwable_print_abi::CallResult>,
) -> Result<i32, native_throwable_print_abi::CallResult> {
    let output = ImmediateLogWriter {
        base: native_core_oj::native_print_writer::writer::WriterBase::new(),
        buffer,
        priority,
        tag,
        written: std::cell::Cell::new(0),
    };
    let size = native_log_println::logger_entry_max_payload()
        .wrapping_sub(34)
        .wrapping_sub(tag.map_or(0, |tag| tag.len() as i32))
        .max(100);
    let writer = crate::native_line_break_buffered_writer::Writer::new(Some(&output), size)
        .map_err(native_throwable_sdk::print_completion_from_callback_failure)?;
    writer
        .println_string(text)
        .map_err(native_throwable_sdk::print_completion_from_callback_failure)?;
    print(&writer)?;
    writer
        .flush()
        .map_err(native_throwable_sdk::print_completion_from_callback_failure)?;
    drop(writer);
    Ok(output.written.get())
}

/// Log.java's original ImmediateLogWriter, without an additional logging authority.
/// - base / original Writer fields / out-object monitor and inherited write cache / call return.
/// - tag / synchronous nullable String borrow / original println_native tag / call return.
struct ImmediateLogWriter<'a> {
    base: native_core_oj::native_print_writer::writer::WriterBase,
    buffer: i32,
    priority: i32,
    tag: Option<&'a [u16]>,
    written: std::cell::Cell<i32>,
}
impl native_core_oj::native_print_writer::writer::Writer for ImmediateLogWriter<'_> {
    fn writer_base(&self) -> &native_core_oj::native_print_writer::writer::WriterBase {
        &self.base
    }
    fn write_chars(
        &self,
        chars: Option<&native_core_oj::native_print_writer::writer::CharArray>,
        off: i32,
        len: i32,
    ) -> native_core_oj::native_print_writer::writer::WriteResult {
        let chars = chars.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // ImmediateLogWriter constructs String(char[],off,len) before calling native logging.
        if off < 0 || len < 0 || len > chars.len().wrapping_sub(off) {
            return Err(
                native_throwable_sdk::string_index_out_of_bounds_message(Some(
                    &format!(
                        "length={}; regionStart={off}; regionLength={len}",
                        chars.len()
                    )
                    .to_utf16_vec(),
                ))
                .into(),
            );
        }
        let units = chars.snapshot(off, len)?;
        #[cfg(target_os = "android")]
        let result = native_log_println::println_buffer_nullable(
            self.buffer,
            self.priority,
            self.tag,
            Some(&units),
        )?;
        #[cfg(not(target_os = "android"))]
        let result = native_log_println::println_buffer(
            self.buffer,
            self.priority,
            self.tag.unwrap_or(&[]),
            &units,
        );
        self.written.set(self.written.get().wrapping_add(result));
        Ok(())
    }
    // Both methods are empty in the original ImmediateLogWriter.
    fn flush(&self) -> native_core_oj::native_print_writer::writer::WriteResult {
        Ok(())
    }
    fn close(&self) -> native_core_oj::native_print_writer::writer::WriteResult {
        Ok(())
    }
}
