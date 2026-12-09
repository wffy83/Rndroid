// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Android effects of SystemServerInitThreadPool, in the services artifact.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::SystemServerInitTaskError;
use native_framework::{native_handler_runtime::CallbackFailure, native_log_output as output,
    native_throwable_sdk as throwable};

pub(super) const TAG: &str = "SystemServerInitThreadPool";

pub(super) fn original(error: CallbackFailure) -> SystemServerInitTaskError {
    SystemServerInitTaskError::from_callback_failure(error.to_string(), error)
}

/// Only the original RuntimeException catch logs and closes the task timing span.
/// An opaque producer does not acquire catch membership from its diagnostic String.
pub(super) fn log_runtime_failure(description: &str, error: &SystemServerInitTaskError)
    -> Result<bool, CallbackFailure> {
    if error.exception().is_normal() { return Ok(false); }
    let source = error.exception().clone_failure();
    let is_runtime = source.readout.operations.runtime_exception;
    let original = unsafe { CallbackFailure::from_uncaught(source) };
    if !is_runtime { return Ok(false); }
    let mut message: Vec<u16> = format!("Failure in {description}: ").to_utf16_vec();
    message.extend(throwable::callback_failure_to_string(&original)?);
    let readout = throwable::borrowed_readout(&original).ok_or_else(|| original.clone())?;
    unsafe { output::write_exception_utf16(output::SYSTEM, 6,
        &TAG.to_utf16_vec(), &message, readout) }
        .map_err(output::LogPrintFailure::into_callback_failure)?;
    Ok(true)
}

pub(super) fn dump_stack_traces() -> Result<(), CallbackFailure> {
    let native = crate::native_watchdog::interesting_native_pids()?;
    // Original null CPU tracker/lastPids/headers/latency and completed native PID future.
    // The shared helper preserves the original synchronous file/dump/prune sequence.
    drop(crate::native_stack_traces_dump_helper::dump_stack_traces(
        &[std::process::id() as i32], Some(&native), None, None)?);
    Ok(())
}

pub(super) fn already_shutdown() -> Result<(), CallbackFailure> {
    // Constructor failure escapes before Slog.wtf, exactly as new Exception() does.
    let exception = throwable::exception_message(None, None)?;
    unsafe { native_framework::native_log_wtf::wtf_exception(
        output::SYSTEM, TAG, "Already shutdown", exception.into_cause()) }
        .map_err(|error| error.into_callback_failure())?;
    Ok(())
}
