// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure transport for the reached Log/Slog WTF overloads. Framework retains reporting state.
use native_handler_runtime::CallbackFailure;
pub use native_log_output::{warning, MAIN, SYSTEM};
use native_throwable_print_abi::Cause;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::ffi::c_void;
/// Original Framework printing failure, retaining its complete primary/suppressed producer lease.
#[derive(Debug)]
pub struct LogPrintFailure(CallbackFailure);
impl LogPrintFailure {
    /// Transfers the original owned Framework failure without wrapping or reclassifying it.
    pub fn into_callback_failure(self) -> CallbackFailure {
        self.0
    }
}
impl std::fmt::Display for LogPrintFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(output)
    }
}
impl std::error::Error for LogPrintFailure {}
extern "C" {
    fn native_log_sdk_wtf_exception(
        tag: *const u16,
        tag_length: usize,
        cause: Cause,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_slog_sdk_wtf_exception(
        tag: *const u16,
        tag_length: usize,
        cause: Cause,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_slog_sdk_wtf_quiet(
        tag: *const u16,
        tag_length: usize,
        message: *const u16,
        message_length: usize,
    ) -> *mut c_void;
    fn native_log_sdk_wtf(
        tag: *const u16,
        tag_length: usize,
        message: *const u16,
        message_length: usize,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_slog_sdk_wtf(
        tag: *const u16,
        tag_length: usize,
        message: *const u16,
        message_length: usize,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_log_sdk_wtf_cause(
        tag: *const u16,
        tag_length: usize,
        message: *const u16,
        message_length: usize,
        cause: Cause,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_slog_sdk_wtf_cause(
        tag: *const u16,
        tag_length: usize,
        message: *const u16,
        message_length: usize,
        cause: Cause,
        output: *mut i32,
    ) -> *mut c_void;
}
fn completion(failure: *mut c_void, output: i32) -> Result<i32, LogPrintFailure> {
    if failure.is_null() {
        Ok(output)
    } else {
        Err(LogPrintFailure(unsafe {
            CallbackFailure::from_owned_handle(failure)
        }))
    }
}
/// Original message-only overload; capture/print/report occur in the Framework producer.
pub fn wtf_message(buffer: i32, tag: &str, message: &str) -> Result<i32, LogPrintFailure> {
    let tag: Vec<u16> = tag.to_utf16_vec();
    let message: Vec<u16> = message.to_utf16_vec();
    let mut output = -1;
    let call = if buffer == SYSTEM {
        native_slog_sdk_wtf
    } else {
        native_log_sdk_wtf
    };
    completion(
        unsafe {
            call(
                tag.as_ptr(),
                tag.len(),
                message.as_ptr(),
                message.len(),
                &mut output,
            )
        },
        output,
    )
}
/// Original cause overload, retaining the same cause until Framework finishes reporting.
/// # Safety
/// Cause transfers one producer-owned immutable lease with resident callbacks; none unwind.
pub unsafe fn wtf_exception(
    buffer: i32,
    tag: &str,
    message: &str,
    cause: Cause,
) -> Result<i32, LogPrintFailure> {
    let tag: Vec<u16> = tag.to_utf16_vec();
    let message: Vec<u16> = message.to_utf16_vec();
    let mut output = -1;
    let call = if buffer == SYSTEM {
        native_slog_sdk_wtf_cause
    } else {
        native_log_sdk_wtf_cause
    };
    completion(
        call(
            tag.as_ptr(),
            tag.len(),
            message.as_ptr(),
            message.len(),
            cause,
            &mut output,
        ),
        output,
    )
}

/// Original nullable/raw UTF-16 message+cause WTF overload, with all state in Framework.
/// # Safety
/// Cause transfers its original owned lease and resident callbacks.
pub unsafe fn wtf_nullable(
    buffer: i32,
    tag: Option<&[u16]>,
    message: Option<&[u16]>,
    cause: Cause,
) -> Result<i32, LogPrintFailure> {
    let call = if buffer == SYSTEM {
        native_slog_sdk_wtf_cause
    } else {
        native_log_sdk_wtf_cause
    };
    let mut output = -1;
    completion(
        call(
            tag.map_or(std::ptr::null(), <[u16]>::as_ptr),
            tag.map_or(0, <[u16]>::len),
            message.map_or(std::ptr::null(), <[u16]>::as_ptr),
            message.map_or(0, <[u16]>::len),
            cause,
            &mut output,
        ),
        output,
    )
}
/// Original Throwable-only overload, including the original null-Throwable dereference.
/// # Safety
/// Cause transfers one original Throwable lease and all callbacks remain resident.
pub unsafe fn wtf_throwable(
    buffer: i32,
    tag: Option<&[u16]>,
    cause: Cause,
) -> Result<i32, LogPrintFailure> {
    let call = if buffer == SYSTEM {
        native_slog_sdk_wtf_exception
    } else {
        native_log_sdk_wtf_exception
    };
    let mut output = -1;
    completion(
        call(
            tag.map_or(std::ptr::null(), <[u16]>::as_ptr),
            tag.map_or(0, <[u16]>::len),
            cause,
            &mut output,
        ),
        output,
    )
}
/// Original Slog.wtfQuiet on the same shared Log handler.
pub fn slog_wtf_quiet(tag: Option<&[u16]>, message: Option<&[u16]>) -> Result<(), LogPrintFailure> {
    let failure = unsafe {
        native_slog_sdk_wtf_quiet(
            tag.map_or(std::ptr::null(), <[u16]>::as_ptr),
            tag.map_or(0, <[u16]>::len),
            message.map_or(std::ptr::null(), <[u16]>::as_ptr),
            message.map_or(0, <[u16]>::len),
        )
    };
    if failure.is_null() {
        Ok(())
    } else {
        Err(LogPrintFailure(unsafe {
            CallbackFailure::from_owned_handle(failure)
        }))
    }
}
