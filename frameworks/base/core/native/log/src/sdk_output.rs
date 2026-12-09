// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure Log/Slog String-overload transport. Framework owns encoding and liblog dispatch.
use native_handler_failure_client::CallbackFailure;
use native_throwable_sdk::FailureThrowable;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::ffi::c_void;
/// Original main log buffer.
pub const MAIN: i32 = 0;
/// Original system log buffer.
pub const SYSTEM: i32 = 3;
type Record = unsafe extern "C" fn(*const u16, usize, *const u16, usize, *mut i32) -> *mut c_void;
extern "C" {
    fn native_log_sdk_is_loggable(
        tag: *const u16,
        tag_length: usize,
        priority: i32,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_log_sdk_warning_exception(
        tag: *const u16,
        tag_length: usize,
        exception: native_throwable_print_abi::BorrowedException,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_slog_sdk_warning_exception(
        tag: *const u16,
        tag_length: usize,
        exception: native_throwable_print_abi::BorrowedException,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_log_sdk_radio(
        priority: i32,
        tag: *const u16,
        tag_length: usize,
        message: *const u16,
        message_length: usize,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_log_sdk_verbose_cause(
        tag: *const u16,
        tag_length: usize,
        message: *const u16,
        message_length: usize,
        exception: native_throwable_print_abi::BorrowedException,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_log_sdk_info_cause(
        tag: *const u16,
        tag_length: usize,
        message: *const u16,
        message_length: usize,
        exception: native_throwable_print_abi::BorrowedException,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_slog_sdk_verbose_cause(
        tag: *const u16,
        tag_length: usize,
        message: *const u16,
        message_length: usize,
        exception: native_throwable_print_abi::BorrowedException,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_slog_sdk_debug_cause(
        tag: *const u16,
        tag_length: usize,
        message: *const u16,
        message_length: usize,
        exception: native_throwable_print_abi::BorrowedException,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_slog_sdk_info_cause(
        tag: *const u16,
        tag_length: usize,
        message: *const u16,
        message_length: usize,
        exception: native_throwable_print_abi::BorrowedException,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_log_sdk_println(
        priority: i32,
        tag: *const u16,
        tag_length: usize,
        message: *const u16,
        message_length: usize,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_log_sdk_debug_cause(
        tag: *const u16,
        tag_length: usize,
        message: *const u16,
        message_length: usize,
        exception: native_throwable_print_abi::BorrowedException,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_slog_sdk_warning_cause(
        tag: *const u16,
        tag_length: usize,
        message: *const u16,
        message_length: usize,
        exception: native_throwable_print_abi::BorrowedException,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_slog_sdk_error_cause(
        tag: *const u16,
        tag_length: usize,
        message: *const u16,
        message_length: usize,
        exception: native_throwable_print_abi::BorrowedException,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_log_sdk_warning_cause(
        tag: *const u16,
        tag_length: usize,
        message: *const u16,
        message_length: usize,
        exception: native_throwable_print_abi::BorrowedException,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_log_sdk_error_cause(
        tag: *const u16,
        tag_length: usize,
        message: *const u16,
        message_length: usize,
        exception: native_throwable_print_abi::BorrowedException,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_log_sdk_debug(
        tag: *const u16,
        tag_length: usize,
        message: *const u16,
        message_length: usize,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_log_sdk_info(
        tag: *const u16,
        tag_length: usize,
        message: *const u16,
        message_length: usize,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_log_sdk_verbose(
        tag: *const u16,
        tag_length: usize,
        message: *const u16,
        message_length: usize,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_log_sdk_warning(
        tag: *const u16,
        tag_length: usize,
        message: *const u16,
        message_length: usize,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_slog_sdk_debug(
        tag: *const u16,
        tag_length: usize,
        message: *const u16,
        message_length: usize,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_slog_sdk_error(
        tag: *const u16,
        tag_length: usize,
        message: *const u16,
        message_length: usize,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_slog_sdk_info(
        tag: *const u16,
        tag_length: usize,
        message: *const u16,
        message_length: usize,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_slog_sdk_verbose(
        tag: *const u16,
        tag_length: usize,
        message: *const u16,
        message_length: usize,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_slog_sdk_warning(
        tag: *const u16,
        tag_length: usize,
        message: *const u16,
        message_length: usize,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_log_sdk_error(
        tag: *const u16,
        tag_length: usize,
        message: *const u16,
        message_length: usize,
        output: *mut i32,
    ) -> *mut c_void;
}
/// Actual Log/Slog e/w overload, preserving the requested buffer and priority.
/// # Safety
/// The Throwable's owner keeps this readout and original cause chain live through the call.
/// Its callbacks do not unwind, and the Framework producer remains loaded.
pub unsafe fn write_exception_utf16(
    buffer: i32,
    priority: i32,
    tag: &[u16],
    message: &[u16],
    exception: native_throwable_print_abi::BorrowedException,
) -> Result<i32, CallbackFailure> {
    write_exception_nullable(buffer, priority, Some(tag), Some(message), exception)
}

/// Writes the original failure Throwable through its scoped SDK borrow.
pub fn write_failure_throwable(
    buffer: i32, priority: i32, tag: &[u16], message: &[u16], throwable: &FailureThrowable<'_>,
) -> Result<i32, CallbackFailure> {
    write_failure_throwable_nullable(buffer, priority, Some(tag), Some(message), throwable)
}

/// The original Log/Slog overload with a nullable tag and message.
pub fn write_failure_throwable_nullable(
    buffer: i32, priority: i32, tag: Option<&[u16]>, message: Option<&[u16]>,
    throwable: &FailureThrowable<'_>,
) -> Result<i32, CallbackFailure> {
    unsafe { write_exception_nullable(buffer, priority, tag, message, throwable.abi_readout()) }
}

/// Original Log.d(tag, message, Throwable) with a null Throwable.
pub fn debug_without_throwable(tag: &[u16], message: &[u16]) -> Result<i32, CallbackFailure> {
    unsafe { debug_with_exception_utf16(tag, message, None) }
}

/// Original Log/Slog nullable message with the same Throwable writer. In
/// particular Log.e(TAG,e.getMessage(),e) preserves a legitimate null message
/// at printlns, rather than substituting an empty String or Throwable.toString.
/// # Safety
/// The same producer owns the borrowed Throwable/readout through this call;
/// its callbacks remain loaded and cannot unwind. Nonnull spans are readable.
pub unsafe fn write_exception_nullable(
    buffer: i32,
    priority: i32,
    tag: Option<&[u16]>,
    message: Option<&[u16]>,
    exception: native_throwable_print_abi::BorrowedException,
) -> Result<i32, CallbackFailure> {
    let call = match (buffer, priority) {
        (MAIN, 2) => native_log_sdk_verbose_cause,
        (MAIN, 3) => native_log_sdk_debug_cause,
        (MAIN, 4) => native_log_sdk_info_cause,
        (MAIN, 6) => native_log_sdk_error_cause,
        (MAIN, 5) => native_log_sdk_warning_cause,
        (SYSTEM, 2) => native_slog_sdk_verbose_cause,
        (SYSTEM, 3) => native_slog_sdk_debug_cause,
        (SYSTEM, 4) => native_slog_sdk_info_cause,
        (SYSTEM, 6) => native_slog_sdk_error_cause,
        (SYSTEM, 5) => native_slog_sdk_warning_cause,
        // This SDK helper denotes public Log/Slog overloads, whose priority is one of
        // the five declared levels. Arbitrary printlns(buffer,priority) stays in its owner.
        _ => {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Log/Slog Throwable transport requires MAIN/SYSTEM and a declared level",
            )))
        }
    };
    let mut output = -1;
    let failure = call(
        tag.map_or(std::ptr::null(), <[u16]>::as_ptr),
        tag.map_or(0, <[u16]>::len),
        message.map_or(std::ptr::null(), <[u16]>::as_ptr),
        message.map_or(0, <[u16]>::len),
        exception,
        &mut output,
    );
    if failure.is_null() {
        Ok(output)
    } else {
        Err(CallbackFailure::from_owned_handle(failure))
    }
}

/// Original Log.d(tag,message,Throwable), including printlns' newline and splitting
/// when Throwable is genuinely null. It is not the two-String single-record ingress.
/// # Safety
/// A present readout has a non-null context owned by its retained original Throwable;
/// all callbacks remain resident through this synchronous call and cannot unwind.
pub unsafe fn debug_with_exception_utf16(
    tag: &[u16],
    message: &[u16],
    exception: Option<native_throwable_print_abi::BorrowedException>,
) -> Result<i32, CallbackFailure> {
    let mut output = -1;
    let failure = native_log_sdk_debug_cause(
        tag.as_ptr(),
        tag.len(),
        message.as_ptr(),
        message.len(),
        exception.unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE),
        &mut output,
    );
    if failure.is_null() {
        Ok(output)
    } else {
        Err(CallbackFailure::from_owned_handle(failure))
    }
}

/// Original Log.w(tag,message,Throwable), not the existing error-overload adapter.
/// # Safety
/// The original Throwable/cause readout and producer code are retained through
/// this synchronous call; none of their callbacks may unwind.
pub unsafe fn warning_with_exception_utf16(
    tag: &[u16],
    message: &[u16],
    exception: native_throwable_print_abi::BorrowedException,
) -> Result<i32, CallbackFailure> {
    let mut output = -1;
    let failure = native_log_sdk_warning_cause(
        tag.as_ptr(),
        tag.len(),
        message.as_ptr(),
        message.len(),
        exception,
        &mut output,
    );
    if failure.is_null() {
        Ok(output)
    } else {
        Err(CallbackFailure::from_owned_handle(failure))
    }
}
fn record(
    call: Record,
    tag: Option<&[u16]>,
    message: Option<&[u16]>,
) -> Result<i32, CallbackFailure> {
    let mut output = -1;
    let failure = unsafe {
        call(
            tag.map_or(std::ptr::null(), <[u16]>::as_ptr),
            tag.map_or(0, <[u16]>::len),
            message.map_or(std::ptr::null(), <[u16]>::as_ptr),
            message.map_or(0, <[u16]>::len),
            &mut output,
        )
    };
    if failure.is_null() {
        Ok(output)
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}
// Radio uses the original module-lib Log API. The Native image constructor's
// CRASH diagnostics use the existing native liblog boundary; neither route is
// a MAIN fallback or a Throwable/printlns writer.
fn record_in_buffer(buffer: i32, priority: i32, call: Record,
    tag: Option<&[u16]>, message: Option<&[u16]>) -> Result<i32, CallbackFailure> {
    match buffer {
        1 => log_to_radio_buffer(priority, tag, message),
        4 => match message {
            Some(message) => Ok(native_crash_record(priority, tag, message)),
            // Reuse the real shared null-message throw before any tag conversion.
            // Its priority/buffer do not reach liblog on this failure branch.
            None => record(native_log_sdk_error, tag, None),
        },
        _ => record(call, tag, message),
    }
}
fn native_crash_record(priority: i32, tag: Option<&[u16]>, message: &[u16]) -> i32 {
    extern "C" {
        fn native_platform_string_encoded_length(input: *const u16, length: usize) -> usize;
        fn native_platform_string_encode(input: *const u16, length: usize,
            output: *mut std::ffi::c_char) -> usize;
        fn __android_log_buf_write(buffer: i32, priority: i32,
            tag: *const std::ffi::c_char, message: *const std::ffi::c_char) -> i32;
    }
    fn encode(units: &[u16]) -> Vec<u8> {
        // Same existing platform codec as Log's resident println primitive:
        // long zero, four-byte supplementary pairs, unchanged lone surrogates.
        let length = unsafe { native_platform_string_encoded_length(units.as_ptr(), units.len()) };
        let mut encoded = vec![0; length + 1];
        unsafe { native_platform_string_encode(units.as_ptr(), units.len(), encoded.as_mut_ptr().cast()); }
        encoded
    }
    // Primitive Native diagnostics retain their original private owned temporary
    // allocation behavior. Vec retirement also covers a negative liblog return.
    let tag = tag.map(encode);
    let message = encode(message);
    unsafe { __android_log_buf_write(4, priority,
        tag.as_ref().map_or(std::ptr::null(), |tag| tag.as_ptr().cast()),
        message.as_ptr().cast()) }
}
fn required(buffer: i32, priority: i32, call: Record, tag: &str, message: &str) -> i32 {
    record_in_buffer(
        buffer, priority, call,
        Some(&tag.to_utf16_vec()),
        Some(&message.to_utf16_vec()),
    )
    .expect("required Log message does not take the null-message failure")
}
/// Original Log.println(int,String,String). Framework preserves arbitrary
/// UTF-16, nullable tag/message, caller priority, MAIN, null failure and liblog's
/// integer return. In particular ASSERT is not rewritten to ERROR or Log.wtf.
pub fn println(
    priority: i32,
    tag: Option<&[u16]>,
    message: Option<&[u16]>,
) -> Result<i32, CallbackFailure> {
    let mut output = -1;
    let failure = unsafe {
        native_log_sdk_println(
            priority,
            tag.map_or(std::ptr::null(), <[u16]>::as_ptr),
            tag.map_or(0, <[u16]>::len),
            message.map_or(std::ptr::null(), <[u16]>::as_ptr),
            message.map_or(0, <[u16]>::len),
            &mut output,
        )
    };
    if failure.is_null() {
        Ok(output)
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}

/// Original nullable String overload, preserving the producer-owned null-message failure.
pub fn error_nullable(
    buffer: i32,
    tag: Option<&[u16]>,
    message: Option<&[u16]>,
) -> Result<i32, CallbackFailure> {
    record_in_buffer(
        buffer, 6,
        if buffer == SYSTEM {
            native_slog_sdk_error
        } else {
            native_log_sdk_error
        },
        tag,
        message,
    )
}
/// Original nullable Log/Slog.w String overload; encoding/truncation stay in its owner.
pub fn warning_nullable(
    buffer: i32,
    tag: Option<&[u16]>,
    message: Option<&[u16]>,
) -> Result<i32, CallbackFailure> {
    record_in_buffer(
        buffer, 5,
        if buffer == SYSTEM {
            native_slog_sdk_warning
        } else {
            native_log_sdk_warning
        },
        tag,
        message,
    )
}
/// Original non-null Log/Slog.debug String overload, one backend record.
pub fn debug(buffer: i32, tag: &str, message: &str) -> i32 {
    required(
        buffer, 3,
        if buffer == SYSTEM {
            native_slog_sdk_debug
        } else {
            native_log_sdk_debug
        },
        tag,
        message,
    )
}
/// Original debug single-record ingress, without Throwable splitting or a new newline.
pub fn debug_record(buffer: i32, tag: &str, message: &str) -> i32 {
    debug(buffer, tag, message)
}
/// Original nullable debug overload, preserving the same producer-owned failure.
pub fn debug_nullable(
    buffer: i32,
    tag: Option<&[u16]>,
    message: Option<&[u16]>,
) -> Result<i32, CallbackFailure> {
    record_in_buffer(
        buffer, 3,
        if buffer == SYSTEM {
            native_slog_sdk_debug
        } else {
            native_log_sdk_debug
        },
        tag,
        message,
    )
}
/// Original non-null Log/Slog.error String overload, one backend record.
pub fn error(buffer: i32, tag: &str, message: &str) -> i32 {
    required(
        buffer, 6,
        if buffer == SYSTEM {
            native_slog_sdk_error
        } else {
            native_log_sdk_error
        },
        tag,
        message,
    )
}
/// Original error single-record ingress, without Throwable splitting or a new newline.
pub fn error_record(buffer: i32, tag: &str, message: &str) -> i32 {
    error(buffer, tag, message)
}
/// Original non-null Log/Slog.info String overload, one backend record.
pub fn info(buffer: i32, tag: &str, message: &str) -> i32 {
    required(
        buffer, 4,
        if buffer == SYSTEM {
            native_slog_sdk_info
        } else {
            native_log_sdk_info
        },
        tag,
        message,
    )
}
/// Original nullable Log/Slog.i String overload, retaining arbitrary Java UTF-16
/// and the shared owner's encoding, single-record write and original failure.
pub fn info_nullable(
    buffer: i32,
    tag: Option<&[u16]>,
    message: Option<&[u16]>,
) -> Result<i32, CallbackFailure> {
    record_in_buffer(
        buffer, 4,
        if buffer == SYSTEM {
            native_slog_sdk_info
        } else {
            native_log_sdk_info
        },
        tag,
        message,
    )
}
/// Original info single-record ingress, without Throwable splitting or a new newline.
pub fn info_record(buffer: i32, tag: &str, message: &str) -> i32 {
    info(buffer, tag, message)
}
/// Original non-null Log/Slog.verbose String overload, one backend record.
pub fn verbose(buffer: i32, tag: &str, message: &str) -> i32 {
    required(
        buffer, 2,
        if buffer == SYSTEM {
            native_slog_sdk_verbose
        } else {
            native_log_sdk_verbose
        },
        tag,
        message,
    )
}
/// Original verbose single-record ingress, without Throwable splitting or a new newline.
pub fn verbose_record(buffer: i32, tag: &str, message: &str) -> i32 {
    verbose(buffer, tag, message)
}
/// Original nullable verbose overload, preserving the same producer-owned failure.
pub fn verbose_nullable(
    buffer: i32,
    tag: Option<&[u16]>,
    message: Option<&[u16]>,
) -> Result<i32, CallbackFailure> {
    record_in_buffer(
        buffer, 2,
        if buffer == SYSTEM {
            native_slog_sdk_verbose
        } else {
            native_log_sdk_verbose
        },
        tag,
        message,
    )
}
/// Original non-null Log/Slog.warning String overload, one backend record.
pub fn warning(buffer: i32, tag: &str, message: &str) -> i32 {
    required(
        buffer, 5,
        if buffer == SYSTEM {
            native_slog_sdk_warning
        } else {
            native_log_sdk_warning
        },
        tag,
        message,
    )
}
/// Original warning single-record ingress, without Throwable splitting or a new newline.
pub fn warning_record(buffer: i32, tag: &str, message: &str) -> i32 {
    warning(buffer, tag, message)
}
/// Original isLoggable policy remains in the mature shared liblog provider.
pub fn is_loggable(tag: &str, priority: i32) -> bool {
    extern "C" {
        fn __android_log_is_loggable(priority: i32, tag: *const std::ffi::c_char, default_priority: i32) -> i32;
    }
    let mut bytes = Vec::with_capacity(tag.len());
    for byte in tag.bytes() {
        if byte == 0 {
            bytes.extend_from_slice(&[0xc0, 0x80]);
        } else {
            bytes.push(byte);
        }
    }
    let tag = std::ffi::CString::new(bytes).expect("original platform encoding has no NUL byte");
    unsafe { __android_log_is_loggable(priority, tag.as_ptr(), 4) != 0 }
}

/// Original module-lib radio-buffer operation; the shared owner validates nullable message.
pub fn log_to_radio_buffer(
    priority: i32,
    tag: Option<&[u16]>,
    message: Option<&[u16]>,
) -> Result<i32, CallbackFailure> {
    priority_record(native_log_sdk_radio, priority, tag, message)
}
fn priority_record(
    call: unsafe extern "C" fn(i32, *const u16, usize, *const u16, usize, *mut i32) -> *mut c_void,
    priority: i32,
    tag: Option<&[u16]>,
    message: Option<&[u16]>,
) -> Result<i32, CallbackFailure> {
    let mut output = -1;
    let failure = unsafe {
        call(
            priority,
            tag.map_or(std::ptr::null(), <[u16]>::as_ptr),
            tag.map_or(0, <[u16]>::len),
            message.map_or(std::ptr::null(), <[u16]>::as_ptr),
            message.map_or(0, <[u16]>::len),
            &mut output,
        )
    };
    if failure.is_null() {
        Ok(output)
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}
/// Original Log/Slog.w(tag,Throwable), with each owner's distinct header handling.
/// # Safety
/// Any original Throwable/cause readout remains retained through this synchronous call.
pub unsafe fn warning_exception(
    buffer: i32,
    tag: Option<&[u16]>,
    exception: Option<native_throwable_print_abi::BorrowedException>,
) -> Result<i32, CallbackFailure> {
    let call = if buffer == SYSTEM {
        native_slog_sdk_warning_exception
    } else {
        native_log_sdk_warning_exception
    };
    let mut output = -1;
    let failure = call(
        tag.map_or(std::ptr::null(), <[u16]>::as_ptr),
        tag.map_or(0, <[u16]>::len),
        exception.unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE),
        &mut output,
    );
    if failure.is_null() {
        Ok(output)
    } else {
        Err(CallbackFailure::from_owned_handle(failure))
    }
}

/// Nullable UTF-16 isLoggable, including original shared-owner allocation failures.
pub fn is_loggable_nullable(tag: Option<&[u16]>, priority: i32) -> Result<bool, CallbackFailure> {
    let mut output = false;
    let failure = unsafe {
        native_log_sdk_is_loggable(
            tag.map_or(std::ptr::null(), <[u16]>::as_ptr),
            tag.map_or(0, <[u16]>::len),
            priority,
            &mut output,
        )
    };
    if failure.is_null() {
        Ok(output)
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}
