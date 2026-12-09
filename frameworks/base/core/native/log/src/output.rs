// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original android/util/Log.java and Slog.java record and Throwable output members.

#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[cfg(not(native_framework_libcore))]
extern crate self as native_log_output;
#[cfg(not(native_framework_libcore))]
extern crate native_log_lines;
#[cfg(not(native_framework_libcore))]
extern crate native_log_stack_trace;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::ffi::CString;
use std::os::raw::c_char;

/// Original main log buffer.
pub const MAIN: i32 = 0;
/// Original system log buffer used by Slog.
pub const SYSTEM: i32 = 3;
/// Original class constants, with no new logging state.
pub use native_log_println::{
    is_debug_loggable,
    ASSERT, DEBUG, ERROR, INFO, LOG_ID_CRASH, LOG_ID_EVENTS, LOG_ID_MAIN, LOG_ID_RADIO,
    LOG_ID_SYSTEM, VERBOSE, WARN,
};
/// Original getStackTraceString cause traversal and StringWriter path.
pub use crate::native_log_stack_trace::get_stack_trace_string;

/// Original non-null String query through Log's shared liblog backend; no private cache.
pub fn is_loggable(tag: &str, priority: i32) -> bool {
    native_log_println::is_loggable(Some(&tag.to_utf16_vec()), priority)
}

extern "C" {
    fn __android_log_error_write(
        tag: i32,
        issue: *const c_char,
        uid: i32,
        data: *const c_char,
        data_length: u32,
    ) -> i32;
}

fn android_log_string(value: &str) -> CString {
    // Android 14 GetStringUTFChars: four-byte supplementary UTF-8, but C0 80 for NUL.
    let mut bytes = Vec::with_capacity(value.len());
    for byte in value.bytes() {
        if byte == 0 {
            bytes.extend_from_slice(&[0xc0, 0x80]);
        } else {
            bytes.push(byte);
        }
    }
    CString::new(bytes).expect("Android log string has no NUL bytes")
}

/// Writes the platform SafetyNet `[issue, uid, description]` event to LOG_ID_EVENTS using
/// liblog's original typed writer, truncation, and context cleanup. Issue tags follow liblog's
/// 32-byte limit. This is not a text ERROR or a LOG_ID_SECURITY record.
pub fn security_event(issue: &str, uid: i32, description: &str) -> i32 {
    // EventLog's original string boundary uses four-byte UTF-8 for supplementary characters,
    // but encodes embedded NUL as C0 80 (ART jni_internal.cc kUtfUseShortZero=false).
    // Keep those observable bytes without retaining JNI or any Java string machinery.
    let issue = android_log_string(issue);
    let description = android_log_string(description);
    unsafe {
        __android_log_error_write(
            0x534e4554,
            issue.as_ptr(),
            uid,
            description.as_ptr(),
            description.as_bytes().len().min(u32::MAX as usize) as u32,
        )
    }
}

/// Original ERROR String overload, one liblog record without an appended newline.
/// liblog retains its original byte truncation.
pub fn error(buffer: i32, tag: &str, text: &str) -> i32 {
    write(buffer, 6, tag, text)
}

/// Original WARN String overload, one liblog record.
pub fn warning(buffer: i32, tag: &str, text: &str) -> i32 {
    write(buffer, 5, tag, text)
}

/// Writes INFO through the original shared liblog output path.
pub fn info(buffer: i32, tag: &str, text: &str) -> i32 {
    write(buffer, 4, tag, text)
}

/// Writes DEBUG through the same liblog buffer and priority filtering.
pub fn debug(buffer: i32, tag: &str, text: &str) -> i32 {
    write(buffer, 3, tag, text)
}

/// Original Log.d(String) single record, including embedded newlines and liblog truncation.
/// This is not Log.printlns' Throwable-oriented splitting or an added newline.
pub fn debug_record(buffer: i32, tag: &str, text: &str) -> i32 {
    native_log_println::println_buffer(buffer, 3, &tag.to_utf16_vec(), &text.to_utf16_vec())
}

/// Original Slog.i(String,String) single record, without printlns' added newline/splitting.
pub fn info_record(buffer: i32, tag: &str, text: &str) -> i32 {
    native_log_println::println_buffer(buffer, 4, &tag.to_utf16_vec(), &text.to_utf16_vec())
}

/// Original Slog.e(String,String) single record, distinct from its Throwable overload.
pub fn error_record(buffer: i32, tag: &str, text: &str) -> i32 {
    native_log_println::println_buffer(buffer, 6, &tag.to_utf16_vec(), &text.to_utf16_vec())
}

/// Original Slog.w(String,String) single record, distinct from the Throwable overload.
pub fn warning_record(buffer: i32, tag: &str, text: &str) -> i32 {
    native_log_println::println_buffer(buffer, 5, &tag.to_utf16_vec(), &text.to_utf16_vec())
}

/// Writes VERBOSE without promoting the original diagnostic priority.
pub fn verbose(buffer: i32, tag: &str, text: &str) -> i32 {
    write(buffer, 2, tag, text)
}

fn write(buffer: i32, priority: i32, tag: &str, text: &str) -> i32 {
    native_log_println::println_buffer(buffer, priority, &tag.to_utf16_vec(), &text.to_utf16_vec())
}

/// Original Log/Slog String overload for required UTF-16 Strings: one native record,
/// preserving the requested buffer/priority and original liblog return without adding LF.
/// Nullable/public boundaries use record_nullable and preserve their original thrown failure.
pub fn record_utf16(buffer: i32, priority: i32, tag: &[u16], text: &[u16]) -> i32 {
    native_log_println::println_buffer(buffer, priority, tag, text)
}

pub use crate::native_log_lines::{write_exception_utf16, printlns, NativePrinter, printlns_native, printlns_native_with};

#[cfg(target_os = "android")]
unsafe fn sdk_record(
    buffer: i32,
    priority: i32,
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    output: *mut i32,
) -> *mut std::ffi::c_void {
    output.write(-1);
    let tag = (!tag.is_null()).then(|| std::slice::from_raw_parts(tag, tag_length));
    let message = (!message.is_null()).then(|| std::slice::from_raw_parts(message, message_length));
    match native_log_println::println_buffer_nullable(buffer, priority, tag, message) {
        Ok(result) => {
            output.write(result);
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// Same original Log.d/Slog.d body for resident Framework Rust callers.
/// APPs still call its pure SDK; this does not introduce a second logger or C ABI.
#[cfg(target_os = "android")]
pub fn debug_nullable(
    buffer: i32,
    tag: Option<&[u16]>,
    message: Option<&[u16]>,
) -> Result<i32, native_handler_runtime::CallbackFailure> {
    record_nullable(buffer, 3, tag, message)
}

/// Resident Log/Slog.v delegates to the same nullable original producer.
#[cfg(target_os = "android")]
pub fn verbose_nullable(
    buffer: i32,
    tag: Option<&[u16]>,
    message: Option<&[u16]>,
) -> Result<i32, native_handler_runtime::CallbackFailure> {
    record_nullable(buffer, 2, tag, message)
}

/// Original println_native record shared by all five Log/Slog levels.
#[cfg(target_os = "android")]
pub fn record_nullable(
    buffer: i32,
    priority: i32,
    tag: Option<&[u16]>,
    message: Option<&[u16]>,
) -> Result<i32, native_handler_runtime::CallbackFailure> {
    native_log_println::println_buffer_nullable(buffer, priority, tag, message)
}

/// Resident Log/Slog.e uses the same existing producer and original failure object.
#[cfg(target_os = "android")]
pub fn error_nullable(
    buffer: i32,
    tag: Option<&[u16]>,
    message: Option<&[u16]>,
) -> Result<i32, native_handler_runtime::CallbackFailure> {
    record_nullable(buffer, 6, tag, message)
}
/// Resident Log/Slog.w; APPs continue using the stateless SDK to this owner.
#[cfg(target_os = "android")]
pub fn warning_nullable(
    buffer: i32,
    tag: Option<&[u16]>,
    message: Option<&[u16]>,
) -> Result<i32, native_handler_runtime::CallbackFailure> {
    record_nullable(buffer, 5, tag, message)
}
/// Resident Log/Slog.i; no second logger or C definition is introduced.
#[cfg(target_os = "android")]
pub fn info_nullable(
    buffer: i32,
    tag: Option<&[u16]>,
    message: Option<&[u16]>,
) -> Result<i32, native_handler_runtime::CallbackFailure> {
    record_nullable(buffer, 4, tag, message)
}

/// Original Log.println(int,String,String), keeping its exact caller priority
/// and MAIN single-record backend rather than printlns' added newline/splitting.
/// # Safety
/// Non-null UTF-16 spans are readable for their lengths; output is writable.
// API: M:android.util.Log#println(int,String,String)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_log_sdk_println(
    priority: i32,
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    output: *mut i32,
) -> *mut std::ffi::c_void {
    sdk_record(
        MAIN,
        priority,
        tag,
        tag_length,
        message,
        message_length,
        output,
    )
}

/// Original android.util.Log.d(String,String), including nullable tag/message handling.
/// # Safety
/// Non-null UTF-16 spans are readable for their lengths; output is writable.
// API: M:android.util.Log#d(String,String)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_log_sdk_debug(
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    output: *mut i32,
) -> *mut std::ffi::c_void {
    sdk_record(0, 3, tag, tag_length, message, message_length, output)
}

/// Original android.util.Log.i(String,String), including nullable tag/message handling.
/// # Safety
/// Non-null UTF-16 spans are readable for their lengths; output is writable.
// API: M:android.util.Log#i(String,String)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_log_sdk_info(
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    output: *mut i32,
) -> *mut std::ffi::c_void {
    sdk_record(0, 4, tag, tag_length, message, message_length, output)
}

/// Original android.util.Log.v(String,String), including nullable tag/message handling.
/// # Safety
/// Non-null UTF-16 spans are readable for their lengths; output is writable.
// API: M:android.util.Log#v(String,String)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_log_sdk_verbose(
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    output: *mut i32,
) -> *mut std::ffi::c_void {
    sdk_record(0, 2, tag, tag_length, message, message_length, output)
}

/// Original android.util.Log.w(String,String), including nullable tag/message handling.
/// # Safety
/// Non-null UTF-16 spans are readable for their lengths; output is writable.
// API: M:android.util.Log#w(String,String)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_log_sdk_warning(
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    output: *mut i32,
) -> *mut std::ffi::c_void {
    sdk_record(0, 5, tag, tag_length, message, message_length, output)
}

/// Original android.util.Slog.d(String,String), including nullable tag/message handling.
/// # Safety
/// Non-null UTF-16 spans are readable for their lengths; output is writable.
// API: M:android.util.Slog#d(String,String)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_slog_sdk_debug(
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    output: *mut i32,
) -> *mut std::ffi::c_void {
    sdk_record(3, 3, tag, tag_length, message, message_length, output)
}

/// Original android.util.Slog.e(String,String), including nullable tag/message handling.
/// # Safety
/// Non-null UTF-16 spans are readable for their lengths; output is writable.
// API: M:android.util.Slog#e(String,String)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_slog_sdk_error(
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    output: *mut i32,
) -> *mut std::ffi::c_void {
    sdk_record(3, 6, tag, tag_length, message, message_length, output)
}

/// Original android.util.Slog.i(String,String), including nullable tag/message handling.
/// # Safety
/// Non-null UTF-16 spans are readable for their lengths; output is writable.
// API: M:android.util.Slog#i(String,String)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_slog_sdk_info(
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    output: *mut i32,
) -> *mut std::ffi::c_void {
    sdk_record(3, 4, tag, tag_length, message, message_length, output)
}

/// Original android.util.Slog.v(String,String), including nullable tag/message handling.
/// # Safety
/// Non-null UTF-16 spans are readable for their lengths; output is writable.
// API: M:android.util.Slog#v(String,String)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_slog_sdk_verbose(
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    output: *mut i32,
) -> *mut std::ffi::c_void {
    sdk_record(3, 2, tag, tag_length, message, message_length, output)
}

/// Original android.util.Slog.w(String,String), including nullable tag/message handling.
/// # Safety
/// Non-null UTF-16 spans are readable for their lengths; output is writable.
// API: M:android.util.Slog#w(String,String)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_slog_sdk_warning(
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    output: *mut i32,
) -> *mut std::ffi::c_void {
    sdk_record(3, 5, tag, tag_length, message, message_length, output)
}

/// Existing name for the canonical shared Throwable completion conversion; no Log-private
/// exception, stack capture or ownership capsule is constructed here.
#[cfg(target_os = "android")]
pub struct LogPrintFailure;
#[cfg(target_os = "android")]
impl LogPrintFailure {
    /// Transfers the original completion to the shared CoreOj Throwable adapter.
    pub fn into_callback_failure(
        result: native_throwable_print_abi::CallResult,
    ) -> native_handler_runtime::CallbackFailure {
        match result {
            native_throwable_print_abi::CallResult::NullReceiver => {
                native_throwable_sdk::null_pointer_failure()
            }
            result => native_throwable_sdk::callback_failure_from_print_completion(result),
        }
    }
}

/// Write the original Log record and let the calling framework owner propagate its failure.
///
/// The caller retains the Throwable and all producer callbacks through this call.
#[cfg(native_framework_libcore)]
pub(crate) unsafe fn write_exception_callback_failure(
    buffer: i32,
    priority: i32,
    tag: &[u16],
    message: &[u16],
    exception: native_throwable_print_abi::BorrowedException,
) -> Result<i32, native_handler_runtime::CallbackFailure> {
    printlns(buffer, priority, Some(tag), Some(message),
        (!exception.context.is_null()).then_some(exception))
        .map_err(LogPrintFailure::into_callback_failure)
}

/// Original Log.d(String,String,Throwable), including the null-Throwable printlns path.
/// # Safety
/// Non-null UTF-16 backings and any original Throwable readout remain live;
/// output is writable, and all producer callbacks remain resident without unwinding.
// API: M:android.util.Log#d(String,String,Throwable)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_log_sdk_debug_cause(
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    exception: native_throwable_print_abi::BorrowedException,
    output: *mut i32,
) -> *mut std::ffi::c_void {
    sdk_exception_cause(
        (0, 3),
        tag,
        tag_length,
        message,
        message_length,
        exception,
        output,
    )
}

/// Original Log.e(String,String,Throwable) using the same line writer and failure completion.
/// A null Throwable means no exception; tag and message retain their original null semantics.
/// # Safety
/// Non-null UTF-16 backings and the borrowed Throwable remain live; output is writable.
/// All producer readout callbacks remain resident and do not unwind.
// API: M:android.util.Log#e(String,String,Throwable)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_log_sdk_error_cause(
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    exception: native_throwable_print_abi::BorrowedException,
    output: *mut i32,
) -> *mut std::ffi::c_void {
    sdk_exception_cause(
        (0, 6),
        tag,
        tag_length,
        message,
        message_length,
        exception,
        output,
    )
}

/// Same Log.printlns owner for original Log.w(String,String,Throwable).
/// # Safety
/// Non-null spans/readout remain live through the call, output is writable,
/// and every producer callback remains resident and cannot unwind.
// API: M:android.util.Log#w(String,String,Throwable)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_log_sdk_warning_cause(
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    exception: native_throwable_print_abi::BorrowedException,
    output: *mut i32,
) -> *mut std::ffi::c_void {
    sdk_exception_cause(
        (0, 5),
        tag,
        tag_length,
        message,
        message_length,
        exception,
        output,
    )
}

/// Original Slog.w(String,String,Throwable): format completely, then write one system record.
/// # Safety
/// Both spans and the same producer readout are live for this synchronous call.
// API: M:android.util.Slog#w(String,String,Throwable)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_slog_sdk_warning_cause(
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    exception: native_throwable_print_abi::BorrowedException,
    output: *mut i32,
) -> *mut std::ffi::c_void {
    sdk_slog_exception_cause(
        5,
        tag,
        tag_length,
        message,
        message_length,
        exception,
        output,
    )
}
/// Original Slog.e(String,String,Throwable), not Log.e's main-buffer overload.
/// # Safety
/// Both spans and the same producer readout are live for this synchronous call.
// API: M:android.util.Slog#e(String,String,Throwable)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_slog_sdk_error_cause(
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    exception: native_throwable_print_abi::BorrowedException,
    output: *mut i32,
) -> *mut std::ffi::c_void {
    sdk_slog_exception_cause(
        6,
        tag,
        tag_length,
        message,
        message_length,
        exception,
        output,
    )
}

#[cfg(target_os = "android")]
unsafe fn sdk_slog_exception_cause(
    priority: i32,
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    exception: native_throwable_print_abi::BorrowedException,
    output: *mut i32,
) -> *mut std::ffi::c_void {
    output.write(-1);
    let tag = (!tag.is_null()).then(|| std::slice::from_raw_parts(tag, tag_length));
    let message = (!message.is_null()).then(|| std::slice::from_raw_parts(message, message_length));
    match slog_with_exception(
        priority,
        tag,
        Some(message),
        (!exception.context.is_null()).then_some(exception),
    ) {
        Ok(written) => {
            output.write(written);
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// Original Slog Throwable overloads: form the complete String before a single liblog write.
/// `message=None` selects w(tag,tr); `Some(None)` preserves a null String in msg+'\n'.
/// # Safety
/// The same original Throwable/cause readout is retained through formatting and the write.
#[cfg(target_os = "android")]
pub unsafe fn slog_with_exception(
    priority: i32,
    tag: Option<&[u16]>,
    message: Option<Option<&[u16]>>,
    exception: Option<native_throwable_print_abi::BorrowedException>,
) -> Result<i32, native_handler_runtime::CallbackFailure> {
    let mut text = Vec::new();
    if let Some(message) = message {
        text.extend_from_slice(message.unwrap_or(&[110, 117, 108, 108]));
        text.push(10);
    }
    let stack = crate::native_log_stack_trace::get_stack_trace_string(exception)
        .map_err(LogPrintFailure::into_callback_failure)?;
    text.extend_from_slice(&stack);
    record_nullable(SYSTEM, priority, tag, Some(&text))
}
/// Original Log's five Throwable overloads, including a genuinely null Throwable.
/// # Safety
/// Retains every original Throwable/cause operation through this synchronous call.
#[cfg(target_os = "android")]
pub unsafe fn log_with_exception(
    priority: i32,
    tag: Option<&[u16]>,
    message: Option<&[u16]>,
    exception: Option<native_throwable_print_abi::BorrowedException>,
) -> Result<i32, native_handler_runtime::CallbackFailure> {
    printlns(MAIN, priority, tag, message, exception)
        .map_err(LogPrintFailure::into_callback_failure)
}
/// Original Log.w(tag,tr) has an empty String header, unlike Slog.w(tag,tr).
/// # Safety
/// Any original Throwable and its cause chain are retained through return.
#[cfg(target_os = "android")]
pub unsafe fn warning_exception(
    tag: Option<&[u16]>,
    exception: Option<native_throwable_print_abi::BorrowedException>,
) -> Result<i32, native_handler_runtime::CallbackFailure> {
    log_with_exception(5, tag, Some(&[]), exception)
}
/// Original module-lib Log.logToRadioBuffer, including nullable message failure.
#[cfg(target_os = "android")]
pub fn log_to_radio_buffer(
    priority: i32,
    tag: Option<&[u16]>,
    message: Option<&[u16]>,
) -> Result<i32, native_handler_runtime::CallbackFailure> {
    record_nullable(1, priority, tag, message)
}

#[cfg(target_os = "android")]
unsafe fn sdk_exception_cause(
    (buffer, priority): (i32, i32),
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    exception: native_throwable_print_abi::BorrowedException,
    output: *mut i32,
) -> *mut std::ffi::c_void {
    output.write(-1);
    let tag = (!tag.is_null()).then(|| std::slice::from_raw_parts(tag, tag_length));
    let message = (!message.is_null()).then(|| std::slice::from_raw_parts(message, message_length));
    match printlns(
        buffer,
        priority,
        tag,
        message,
        (!exception.context.is_null()).then_some(exception),
    ) {
        Ok(written) => {
            output.write(written);
            std::ptr::null_mut()
        }
        Err(failure) => LogPrintFailure::into_callback_failure(failure).into_owned_handle(),
    }
}

/// Original Log.v(tag,message,Throwable).
/// # Safety
/// Spans and the same original Throwable remain live; output is writable.
// API: M:android.util.Log#v(String,String,Throwable)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_log_sdk_verbose_cause(
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    exception: native_throwable_print_abi::BorrowedException,
    output: *mut i32,
) -> *mut std::ffi::c_void {
    sdk_exception_cause(
        (0, 2),
        tag,
        tag_length,
        message,
        message_length,
        exception,
        output,
    )
}

/// Original Log.i(tag,message,Throwable).
/// # Safety
/// Spans and the same original Throwable remain live; output is writable.
// API: M:android.util.Log#i(String,String,Throwable)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_log_sdk_info_cause(
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    exception: native_throwable_print_abi::BorrowedException,
    output: *mut i32,
) -> *mut std::ffi::c_void {
    sdk_exception_cause(
        (0, 4),
        tag,
        tag_length,
        message,
        message_length,
        exception,
        output,
    )
}

/// Original Slog.v(tag,message,Throwable).
/// # Safety
/// Spans and the same original Throwable remain live; output is writable.
// API: M:android.util.Slog#v(String,String,Throwable)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_slog_sdk_verbose_cause(
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    exception: native_throwable_print_abi::BorrowedException,
    output: *mut i32,
) -> *mut std::ffi::c_void {
    sdk_slog_exception_cause(
        2,
        tag,
        tag_length,
        message,
        message_length,
        exception,
        output,
    )
}

/// Original Slog.d(tag,message,Throwable).
/// # Safety
/// Spans and the same original Throwable remain live; output is writable.
// API: M:android.util.Slog#d(String,String,Throwable)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_slog_sdk_debug_cause(
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    exception: native_throwable_print_abi::BorrowedException,
    output: *mut i32,
) -> *mut std::ffi::c_void {
    sdk_slog_exception_cause(
        3,
        tag,
        tag_length,
        message,
        message_length,
        exception,
        output,
    )
}

/// Original Slog.i(tag,message,Throwable).
/// # Safety
/// Spans and the same original Throwable remain live; output is writable.
// API: M:android.util.Slog#i(String,String,Throwable)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_slog_sdk_info_cause(
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    exception: native_throwable_print_abi::BorrowedException,
    output: *mut i32,
) -> *mut std::ffi::c_void {
    sdk_slog_exception_cause(
        4,
        tag,
        tag_length,
        message,
        message_length,
        exception,
        output,
    )
}

/// Original module-lib Log.logToRadioBuffer transport.
/// # Safety
/// Non-null UTF-16 spans are readable and output is writable.
// API: M:android.util.Log#logToRadioBuffer(int,String,String)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_log_sdk_radio(
    priority: i32,
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    output: *mut i32,
) -> *mut std::ffi::c_void {
    sdk_record(
        1,
        priority,
        tag,
        tag_length,
        message,
        message_length,
        output,
    )
}

/// Original Log.w(tag,Throwable), whose header is the empty String.
/// # Safety
/// The original optional Throwable remains live and output is writable.
// API: M:android.util.Log#w(String,Throwable)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_log_sdk_warning_exception(
    tag: *const u16,
    tag_length: usize,
    exception: native_throwable_print_abi::BorrowedException,
    output: *mut i32,
) -> *mut std::ffi::c_void {
    sdk_exception_cause(
        (MAIN, 5),
        tag,
        tag_length,
        [].as_ptr(),
        0,
        exception,
        output,
    )
}
/// Original Slog.w(tag,Throwable), with no added message/newline before getStackTraceString.
/// # Safety
/// The original optional Throwable remains live and output is writable.
// API: M:android.util.Slog#w(String,Throwable)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_slog_sdk_warning_exception(
    tag: *const u16,
    tag_length: usize,
    exception: native_throwable_print_abi::BorrowedException,
    output: *mut i32,
) -> *mut std::ffi::c_void {
    output.write(-1);
    let tag = (!tag.is_null()).then(|| std::slice::from_raw_parts(tag, tag_length));
    match slog_with_exception(
        5,
        tag,
        None,
        (!exception.context.is_null()).then_some(exception),
    ) {
        Ok(written) => {
            output.write(written);
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}
