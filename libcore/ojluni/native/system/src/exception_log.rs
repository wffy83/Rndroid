// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! System.logE and its original JNIHelp GetStackTraceOrSummary operation.
//! This stateless formatting transport does not read or initialize System.err.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_throwable_print_abi::{BorrowedException, CallResult, Format, FormatCode,
    LockedBody, PrintStreamOrWriter};
use std::{cell::RefCell, ffi::{c_char, c_void}};

extern "C" {
    fn native_platform_string_encoded_length(units: *const u16, length: usize) -> usize;
    fn native_platform_string_encode(units: *const u16, length: usize, output: *mut c_char) -> usize;
    fn __android_log_write(priority: i32, tag: *const c_char, text: *const c_char) -> i32;
}
/// Original System.logE(message,null): one record, not Log.printlns' line writer.
fn log_record(priority: i32, message: &[u16]) {
    unsafe {
        let size = native_platform_string_encoded_length(message.as_ptr(), message.len());
        let mut bytes = vec![0u8; size + 1];
        native_platform_string_encode(message.as_ptr(), message.len(), bytes.as_mut_ptr().cast());
        __android_log_write(priority, b"System\0".as_ptr().cast(), bytes.as_ptr().cast());
    }
}
/// Original System.logE(message,null).
pub fn log_error_record(message: &[u16]) { log_record(6, message); }
struct StringWriter { text: RefCell<Vec<u16>>, separator: Vec<u16> }
// These synchronous callbacks accompany the original Throwable.printStackTrace
// target; the scoped private StringWriter never escapes or crosses a thread.
// API: M:java.lang.Throwable#printStackTrace(java.io.PrintWriter)
unsafe extern "C" fn with_lock(_: *const c_void, context: *mut c_void,
    body: LockedBody) -> CallResult {
    body(context);
    CallResult::Complete
}
// API: M:java.lang.Throwable#printStackTrace(java.io.PrintWriter)
unsafe extern "C" fn text(receiver: *const c_void, units: *const u16, length: usize)
    -> CallResult {
    let receiver = &*receiver.cast::<StringWriter>();
    let mut output = receiver.text.borrow_mut();
    if length != 0 { output.extend_from_slice(std::slice::from_raw_parts(units, length)); }
    output.extend_from_slice(&receiver.separator);
    CallResult::Complete
}
// API: M:java.lang.Throwable#printStackTrace(java.io.PrintWriter)
unsafe extern "C" fn object(receiver: *const c_void, value: *const c_void, format: Format)
    -> CallResult {
    // Argument formatting precedes println and no field guard spans virtual code.
    let formatted = format(value);
    if !formatted.failure.payload.is_null() { return CallResult::Format(formatted.failure); }
    if formatted.code != FormatCode::Complete { return CallResult::FormatCode(formatted.code); }
    let result = if formatted.text.units.is_null() {
        text(receiver, [110u16, 117, 108, 108].as_ptr(), 4)
    } else { text(receiver, formatted.text.units, formatted.text.length) };
    if let Some(release) = formatted.text.release { release(formatted.text.context); }
    result
}
fn discard_secondary(result: CallResult) {
    // JNIHelp clears an exception from printStackTrace before falling back to
    // the ORIGINAL Throwable's class/message. It does not replace that object.
    let failures = match result {
        CallResult::Format(failure) => [Some(failure), None],
        CallResult::Print(result) => [Some(result.primary.output.failure),
            Some(result.suppressed.output.failure)],
        _ => [None, None],
    };
    for failure in failures.into_iter().flatten() {
        if !failure.payload.is_null() {
            unsafe { failure.destroy.expect("original secondary formatter owner")(failure.payload); }
        }
    }
}
/// Original System.logE(message,Throwable): header record, then one full
/// stack/summary record with the same original exception still retained.
/// Missing Native readout remains an explicit unsupported result; it is not a
/// fabricated null Throwable, OOM summary, or permission to discard a failure.
/// # Safety
/// The original immutable error lease and all printing operations remain alive
/// through this synchronous call. The formatter may not publish its target.
// Keep the existing owned C-layout completion and its original failure payload, not a box.
#[allow(clippy::result_large_err)]
unsafe fn log_with_exception(priority: i32, message: &[u16], error: BorrowedException)
    -> Result<(), CallResult> {
    log_record(priority, message);
    let text=stack_trace_or_summary(error)?;
    log_record(priority,&text);
    Ok(())
}

/// Original JNIHelp GetStackTraceOrSummary, shared by System and I18n Log.
/// # Safety
/// The caller retains the same original exception and resident printing callbacks throughout.
#[allow(clippy::result_large_err)]
pub unsafe fn stack_trace_or_summary(error:BorrowedException)->Result<Vec<u16>,CallResult>{
    if error.context.is_null() {
        return Err(CallResult::FormatCode(FormatCode::UnsupportedReadout));
    }
    let separator = super::line_separator()
        .ok_or(CallResult::FormatCode(FormatCode::UnsupportedReadout))?;
    let receiver = StringWriter { text: RefCell::new(Vec::new()),
        separator: separator.units().to_vec() };
    let target = PrintStreamOrWriter { receiver: (&receiver as *const StringWriter).cast(),
        with_lock, object, text };
    let printed = native_throwable_print_abi::native_throwable_print_exception(error, &target);
    match printed {
        CallResult::Complete => { let text=receiver.text.into_inner(); return Ok(text); },
        secondary => {
            discard_secondary(secondary);
            // The same original summary, not secondary exception diagnostics.
            let view = error.root().ok_or(CallResult::FormatCode(FormatCode::UnsupportedReadout))?;
            let description = &*view.description;
            let class = description.class_name()
                .ok_or(CallResult::FormatCode(FormatCode::UnsupportedReadout))?;
            let mut summary: Vec<u16> = class.to_utf16_vec();
            if let Some(message) = description.message() {
                summary.extend_from_slice(&[58, 32]);
                summary.extend_from_slice(message);
            }
            return Ok(summary);
        },
    }
}

/// Same System.logE transport and original JNIHelp stack/summary rules.
/// # Safety
/// The original error and callback code remain retained through this call.
pub unsafe fn log_error_with_exception(message: &[u16], error: BorrowedException)
    -> Result<(), CallResult> { log_with_exception(6, message, error) }
/// Original System.logI(message,Throwable), used by Expat's failed URI resolution.
/// # Safety
/// The original error and callback code remain retained through this call.
pub unsafe fn log_info_with_exception(message: &[u16], error: BorrowedException)
    -> Result<(), CallResult> { log_with_exception(4, message, error) }
