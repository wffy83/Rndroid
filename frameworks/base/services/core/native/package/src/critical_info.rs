// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! PackageManagerServiceUtils.logCriticalInfo's original synchronous path.
//! No extra logger, file authority, encoder or date cache belongs to Package.
#[cfg(native_framework_libcore)]
use crate::native_system_time;
#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(any(native_framework_libcore, native_services_image)))]
use native_system_time_client as native_system_time;

#[cfg(native_services_image)]
use native_framework::native_core_oj::native_file_output_stream as file_output;
#[cfg(not(native_services_image))]
use native_file_output_stream_client as file_output;
#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_core_oj::native_simple_date_format_numeric::{ConstructorError, DefaultDateFormat};
use file_output::{Error as OutputError, FileOutputStream};
use native_framework::{native_environment_root as environment, native_event_log_client as events,
    native_fast_print_writer::OutputFastPrintWriter, native_file_utils, native_log_println,
    native_throwable_sdk as throwable};
use native_framework::native_handler_runtime::CallbackFailure;

enum CriticalFailure {
    Output(OutputError),
    Callback(CallbackFailure),
}
impl From<CallbackFailure> for CriticalFailure {
    fn from(error: CallbackFailure) -> Self { Self::Callback(error) }
}
fn output_failure(error: OutputError) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}
fn date_failure(mut error: ConstructorError) -> CallbackFailure {
    match error.take_original_failure() {
        // SAFETY: this is a system_server-private caller. Runtime's resident
        // CapturedError/release_error and the CoreOj ConstructorError destructor
        // live outside APP images. The same phase outlives the original readout
        // and PrintCompletion's release, then retires as the final guard.
        Some(original) => throwable::callback_failure_from_print_completion(
            native_throwable_print_abi::CallResult::Format(original)),
        None => CallbackFailure::new(error),
    }
}
fn file_failure(error: native_file_path_client::OperationError) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}
fn environment_failure(error: environment::DirectoryError) -> CallbackFailure {
    match error {
        environment::DirectoryError::Environment(error) => match error.into_uncaught() {
            Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
            Err(error) => CallbackFailure::new(error),
        },
        environment::DirectoryError::Path(error) => file_failure(error.into()),
    }
}
fn append_record(message: &[u16]) -> Result<(), CriticalFailure> {
    let directory = environment::data_system_directory().map_err(environment_failure)?;
    let file = directory.child(Some(&"uiderrors.txt".to_utf16_vec()))
        .map_err(|error| file_failure(error.into()))?;
    let output = FileOutputStream::open(file.as_utf16(), true).map_err(CriticalFailure::Output)?;
    // Original default FastPrintWriter constructor is false/8192. Constructor
    // failure does not explicitly close out; the same FOS finalizer owns retirement.
    let writer = OutputFastPrintWriter::new_output(Some(output), false)?;
    let mut formatter = DefaultDateFormat::new().map_err(date_failure)?;
    let now = native_system_time::current_time_millis();
    let mut text = formatter.format_one(now).map_err(date_failure)?;
    text.try_reserve(2usize.saturating_add(message.len()))
        .map_err(|_| throwable::out_of_memory_failure())?;
    text.extend_from_slice(&[58, 32]);
    text.extend_from_slice(message);
    writer.println(Some(&text))?;
    // This is not try-with-resources: an earlier unchecked failure skips
    // close and chmod. FastPrintWriter itself catches only its original IOExceptions.
    writer.close()?;
    native_file_utils::set_permissions(file.as_utf16(), 0o774, -1, -1)
        .map_err(|error| match error.into_uncaught() {
            Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
            Err(error) => CallbackFailure::new(error),
        })?;
    Ok(())
}

/// Slog.println -> EventLogTags -> append/date/println/close/permissions.
/// Only the original outer IOException catch suppresses a failure.
pub(super) fn log_critical_info(priority: i32, message: &str) -> Result<(), CallbackFailure> {
    let mut text = Vec::new();
    text.try_reserve(message.len()).map_err(|_| throwable::out_of_memory_failure())?;
    text.extend(message.encode_utf16());
    native_log_println::println_buffer(3, priority,
        &"PackageManager".to_utf16_vec(), &text);
    // log_event_list.cpp removes the implicit list for exactly one item, giving
    // EventLog.writeEvent(int,String)'s original scalar wire, not a one-item list.
    events::write_event_array(3120, Some(&[events::EventItem::StringUtf16(&text)]));
    match append_record(&text) {
        // The original FOS constructor also has a positively declared
        // FileNotFoundException result whose old SDK has no rich readout.
        // Preserve that owner category, rather than changing its empty catch.
        Err(CriticalFailure::Output(error)) if error.is_io() => Ok(()),
        Err(CriticalFailure::Output(error)) => Err(output_failure(error)),
        Err(CriticalFailure::Callback(error)) if throwable::has_catch_membership(&error,
            native_throwable_text_abi::CatchMembership::IOException) => Ok(()),
        Err(CriticalFailure::Callback(error)) => Err(error),
        Ok(()) => Ok(()),
    }
}
