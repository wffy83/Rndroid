// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/telephony/java/com/android/telephony/Rlog.java
// Copyright (C) 2020 The Android Open Source Project

//! Rlog.e(tag, message, Throwable), a single original radio-buffer record, not Log.printlns.
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_throwable_print_abi::{BorrowedException, CallResult};

/// Owns the original printing result, including primary/suppressed output failures.
pub struct LoggingFailure(CallResult);
// SAFETY: CallResult owns only scalar values and transferred BlockGuard Failure
// payloads. That ABI requires concurrent diagnostic access and destruction on the
// final holder's thread. No borrowed logging input is retained here; Drop releases
// each primary/suppressed payload exactly once, in its original allocator owner.
unsafe impl Send for LoggingFailure {}
unsafe impl Sync for LoggingFailure {}
impl std::fmt::Debug for LoggingFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use native_throwable_print_abi::FormatCode;
        let kind = match &self.0 {
            CallResult::FormatCode(FormatCode::UnsupportedReadout) => "UnsupportedReadout",
            CallResult::FormatCode(FormatCode::Allocation) => "Allocation",
            CallResult::FormatCode(FormatCode::InvalidNativeText) => "InvalidNativeText",
            CallResult::FormatCode(FormatCode::Complete) | CallResult::Complete => "Complete",
            CallResult::Format(_) => "Format (original failure retained)",
            CallResult::Print(_) => "Print (original primary/suppressed failures retained)",
            CallResult::Bounds { .. } => "Bounds",
            CallResult::NullReceiver => "NullReceiver",
        };
        write!(f, "Rlog Throwable printing failed: {kind}")
    }
}
impl std::fmt::Display for LoggingFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { std::fmt::Debug::fmt(self, f) }
}
impl std::error::Error for LoggingFailure {}
impl Drop for LoggingFailure {
    fn drop(&mut self) { unsafe {
        match &self.0 {
            CallResult::Format(error) => {
                if !error.payload.is_null() { error.destroy.expect("format owner")(error.payload); }
            },
            CallResult::Print(result) => {
                for error in [&result.primary.output.failure, &result.suppressed.output.failure] {
                    if !error.payload.is_null() { error.destroy.expect("output owner")(error.payload); }
                }
            },
            _ => {},
        }
    } }
}

/// # Safety
/// The exception owner retains its immutable cause chain until logging completes.
// Keep the shared owned CallResult in LoggingFailure without a new error-path allocation.
#[allow(clippy::result_large_err)]
pub unsafe fn error(tag: &str, message: &str, exception: BorrowedException) -> Result<i32, LoggingFailure> {
    let mut text: Vec<u16> = message.to_utf16_vec();
    text.push(10);
    text.extend(crate::native_log_stack_trace::get_stack_trace_string(Some(exception)).map_err(LoggingFailure)?);
    Ok(native_log_println::println_buffer(1, 6, &tag.to_utf16_vec(), &text))
}
