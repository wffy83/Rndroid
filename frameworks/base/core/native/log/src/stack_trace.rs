// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Log.getStackTraceString: original cause suppression and shared StringWriter/FastPrintWriter.

#[cfg(not(native_framework_libcore))]
extern crate self as native_log_stack_trace;
#[cfg(not(native_framework_libcore))]
extern crate native_fast_print_writer;

use native_throwable_print_abi::{BorrowedException, CallResult, FormatCode};
use crate::native_fast_print_writer::StringWriter;
use crate::native_fast_print_writer::FastPrintWriter;

/// # Safety
/// The caller retains the original exception and its immutable cause chain throughout this call.
/// Printers must neither unwind nor retain the borrowed writer.
// Preserve the shared owned printing failure without a new allocation or error transport.
#[allow(clippy::result_large_err)]
pub unsafe fn get_stack_trace_string(exception: Option<BorrowedException>) -> Result<Vec<u16>, CallResult> {
    let Some(exception) = exception else { return Ok(Vec::new()); };
    let mut current = Some(exception);
    while let Some(cause) = current {
        if cause.context.is_null() { return Err(CallResult::FormatCode(FormatCode::UnsupportedReadout)); }
        if cause.operations.unknown_host { return Ok(Vec::new()); }
        current = cause.cause().map_err(CallResult::FormatCode)?;
    }
    let string = StringWriter::new().ok_or(CallResult::FormatCode(FormatCode::Allocation))?;
    let writer = FastPrintWriter::new(&string, false, 256)?;
    let print = exception.operations.print_stack
        .ok_or(CallResult::FormatCode(FormatCode::UnsupportedReadout))?;
    let result = print(exception.context, &writer.target());
    if !matches!(result, CallResult::Complete) { return Err(result); }
    let result = writer.flush();
    if !matches!(result, CallResult::Complete) { return Err(result); }
    string.snapshot().ok_or(CallResult::FormatCode(FormatCode::Allocation))
}
