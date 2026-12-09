// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! UsageStatsService's per-user DE-to-CE migration, before pending-event recovery.
//! `Files.copy(REPLACE_EXISTING)` is a separate original NIO owner. Existing legacy data
//! remains an explicit gate until that owner is paired; first boot and already-migrated data
//! take the complete original marker, corruption, deletion, and failure paths here.
#![allow(dead_code)]

#[cfg(native_services_image)]
use native_framework::native_integer;
#[cfg(not(native_services_image))]
use native_integer_client as native_integer;
#[cfg(target_os = "android")]
use native_framework::native_core_oj::native_file_input_stream as file_stream;
#[cfg(not(target_os = "android"))]
use native_file_input_stream_client as file_stream;
#[cfg(native_services_image)]
use native_framework::native_core_oj::native_file_output_stream as file_output;
#[cfg(not(native_services_image))]
use native_file_output_stream_client as file_output;
#[cfg(target_os = "android")]
use native_framework::native_log_output;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{error, file, unfinished, warning, Result};
use file_stream::{FileInputStream, ScopedInput};
use file_output::{FileOutputStream, ScopedOutput};
use native_file_path_client::FilePath;
use native_framework::native_throwable_sdk as throwable;
use std::error::Error;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

const BACKUP_VERSION: i32 = 4;

fn ensure_directory(path: &Path) -> Result<()> {
    let directory = file(path)?;
    if !directory.mkdirs()? && !directory.exists().map_err(io::Error::from)? {
        let absolute = directory.absolute_file()?;
        let mut message: Vec<u16> = "Usage stats directory does not exist: ".to_utf16_vec();
        message.extend_from_slice(absolute.as_utf16());
        return Err(throwable::illegal_state_message(Some(&message)).into());
    }
    Ok(())
}

/// The original `deleteRecursively`: materialize `listFiles`, recurse in its order, then
/// check exists/delete and log a false result. An unavailable list is not an empty-success
/// condition for deletion of the directory itself.
pub(super) fn delete_recursively(path: &FilePath) -> Result<()> {
    if let Some(children) = path.list_files().map_err(io::Error::from)? {
        for child in &children { delete_recursively(child)?; }
    }
    if path.exists().map_err(io::Error::from)?
        && !path.delete().map_err(io::Error::from)? {
        error(format!("Failed to delete {}", String::from_utf16_lossy(path.as_utf16())));
    }
    Ok(())
}

fn delete_legacy_user_dir(path: &Path, user: i32) -> Result<()> {
    let legacy = file(path)?;
    if legacy.exists().map_err(io::Error::from)? {
        delete_recursively(&legacy)?;
        if legacy.exists().map_err(io::Error::from)? {
            warning(format!("Error occurred while attempting to delete legacy usage stats dir for user {user}"));
        }
    }
    Ok(())
}

/// FileReader's UTF-8 replacement decoding and BufferedReader's CR/LF/CRLF line boundary.
/// Only the requested line is consumed; an empty file is null, not an empty String.
pub(super) fn read_line(reader: &mut impl BufRead, skip_lf: &mut bool)
    -> Result<Option<Vec<u16>>> {
    if *skip_lf {
        if reader.fill_buf()?.first() == Some(&b'\n') { reader.consume(1); }
        *skip_lf = false;
    }
    let mut line = Vec::new();
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok((!line.is_empty()).then(|| String::from_utf8_lossy(&line).to_utf16_vec()));
        }
        let end = available.iter().position(|&byte| byte == b'\n' || byte == b'\r');
        let count = end.unwrap_or(available.len());
        line.try_reserve(count).map_err(|_| throwable::out_of_memory_failure())?;
        line.extend_from_slice(&available[..count]);
        *skip_lf = end.map_or(false, |end| available[end] == b'\r');
        reader.consume(count + usize::from(end.is_some()));
        if end.is_some() {
            return Ok(Some(String::from_utf8_lossy(&line).to_utf16_vec()));
        }
    }
}

/// Positive original IOException facts only. An arbitrary Rust I/O transport, policy
/// failure, allocation error or unavailable Native producer does not enter a Java catch.
pub(super) fn is_io_error(cause: &(dyn Error + 'static)) -> bool {
    if let Some(cause) = cause.downcast_ref::<super::CallbackFailure>() {
        return throwable::has_catch_membership(cause, throwable::CatchMembership::IOException);
    }
    if let Some(cause) = cause.downcast_ref::<file_stream::Error>() {
        return cause.is_io();
    }
    if let Some(cause) = cause.downcast_ref::<file_output::Error>() {
        return cause.is_io();
    }
    if let Some(cause) = cause.downcast_ref::<native_file_path_client::OperationError>() {
        return cause.is_io();
    }
    if let Some(cause) = cause.downcast_ref::<io::Error>() {
        if cause.get_ref().map_or(false, |inner| is_io_error(inner)) { return true; }
        return native_atomic_file::exception_readout(cause).and_then(|readout| unsafe {
            readout.root().and_then(|root| root.description.as_ref())
        }).map_or(false, |description| matches!(description.catch_membership(),
            Some(throwable::CatchMembership::IOException | throwable::CatchMembership::EndOfFile)));
    }
    false
}

/// The narrower disk helpers use original catch(Exception), not catch(any Rust I/O).
pub(super) fn exception_error(cause: &(dyn Error + 'static)) -> bool {
    if is_io_error(cause) { return true; }
    if let Some(cause) = cause.downcast_ref::<super::CallbackFailure>() {
        return throwable::is_exception(cause);
    }
    if let Some(cause) = cause.downcast_ref::<native_file_path_client::OperationError>() {
        return cause.is_runtime_exception();
    }
    if let Some(cause) = cause.downcast_ref::<file_stream::Error>() {
        return cause.is_runtime_exception();
    }
    if let Some(cause) = cause.downcast_ref::<io::Error>() {
        if cause.get_ref().map_or(false, |inner| exception_error(inner)) { return true; }
        return native_atomic_file::exception_readout(cause).map_or(false, |readout|
            !readout.context.is_null() && readout.operations.runtime_exception
                && !readout.operations.java_error && !readout.operations.thread_death);
    }
    false
}

pub(super) fn number_or_io_error(cause: &(dyn Error + 'static)) -> bool {
    is_io_error(cause) || cause.downcast_ref::<super::CallbackFailure>().map_or(false, |cause|
        throwable::has_catch_membership(cause, throwable::CatchMembership::NumberFormat))
}

/// The original TWR primary wins; close is suppressed on that SAME Throwable. If an
/// original Native readout is unavailable, preserve both failures without inventing a class.
pub(super) fn finish_resource<T>(primary: Result<T>, close: Result<()>) -> Result<T> {
    match (primary, close) {
        (Ok(value), Ok(())) => Ok(value),
        (Err(primary), Ok(())) => Err(primary),
        (Ok(_), Err(close)) => Err(close),
        (Err(primary), Err(close)) => {
            let primary = super::callback_failure(primary);
            let close = super::callback_failure(close);
            let readout = throwable::borrowed_readout(&primary);
            let cause = readout.and_then(|_| throwable::retained_cause(&close));
            if let (Some(readout), Some(cause)) = (readout, cause) {
                match unsafe { throwable::add_suppressed(readout, cause) } {
                    Ok(()) => Err(primary.into()),
                    Err(failure) => Err(failure.into()),
                }
            } else {
                Err(primary.into())
            }
        },
    }
}

fn read_marker(path: &FilePath, legacy: &Path, user: i32) -> Result<i32> {
    let mut input = ScopedInput(FileInputStream::open(path.as_utf16())?);
    let primary = (|| -> Result<i32> {
        let mut skip_lf = false;
        let first = read_line(&mut BufReader::new(&mut input), &mut skip_lf)?;
        let version = native_integer::parse_int(first.as_deref())?;
        // The original return is inside the TWR body: legacy deletion precedes close.
        if version >= BACKUP_VERSION { delete_legacy_user_dir(legacy, user)?; }
        Ok(version)
    })();
    finish_resource(primary, input.close().map_err(Into::into))
}

fn write_marker(path: &FilePath) -> Result<()> {
    let mut output = ScopedOutput(FileOutputStream::open(path.as_utf16(), false)?);
    let primary = (|| -> Result<()> {
        writeln!(output, "{BACKUP_VERSION}")?;
        output.flush()?;
        Ok(())
    })();
    finish_resource(primary, output.close().map_err(Into::into))
}

pub(super) fn runtime_cause(cause: Box<dyn Error + Send + Sync>) -> Box<dyn Error + Send + Sync> {
    let original = super::callback_failure(cause);
    // Missing producer readout is not permission to fabricate a Throwable/cause.
    match throwable::retained_cause(&original) {
        Some(cause) => throwable::runtime_exception_cause(cause).into(),
        None => original.into(),
    }
}

/// Called under UsageStatsService.mLock after `mUserUnlockedStates.add` and before DE pending
/// events are read. Returning the CE directory does not imply the user's stats are initialized.
pub(in crate::native_usage_stats_service) fn migrate(data_directory: &Path, user: i32) -> Result<PathBuf> {
    let usage_directory = data_directory.join("system_ce").join(user.to_string())
        .join("usagestats");
    let legacy_directory = data_directory.join("system/usagestats").join(user.to_string());
    ensure_directory(&usage_directory)?;
    let marker_path = usage_directory.join("migrated");
    let marker = file(&marker_path)?;
    if marker.exists().map_err(io::Error::from)? {
        match read_marker(&marker, &legacy_directory, user) {
            Ok(version) if version >= BACKUP_VERSION => {
                return Ok(usage_directory);
            }
            Ok(_) => {},
            Err(cause) if number_or_io_error(cause.as_ref()) => {
                error("Failed to read migration status file, possibly corrupted.".to_owned());
                delete_recursively(&file(&usage_directory)?)?;
                if file(&usage_directory)?.exists().map_err(io::Error::from)? {
                    error("Unable to delete usage stats CE directory.".to_owned());
                    return Err(runtime_cause(cause));
                }
                ensure_directory(&usage_directory)?;
            }
            Err(cause) => return Err(cause),
        }
    }
    native_log_output::info(native_log_output::SYSTEM, "UsageStatsService",
        &format!("Starting migration to system CE for user {user}"));
    if file(&legacy_directory)?.exists().map_err(io::Error::from)? {
        // Original `Files.copy(REPLACE_EXISTING)` walks the legacy tree. Do not put the marker
        // down before that copy succeeds, and never treat existing user data as first boot.
        return Err(unfinished("UsageStatsService legacy Files.copy(REPLACE_EXISTING)"));
    }
    if let Err(cause) = write_marker(&marker) {
        return if is_io_error(cause.as_ref()) {
            error("Failed to write migrated status file".to_owned());
            Err(runtime_cause(cause))
        } else { Err(cause) };
    }
    native_log_output::info(native_log_output::SYSTEM, "UsageStatsService",
        &format!("Finished migration to system CE for user {user}"));
    delete_legacy_user_dir(&legacy_directory, user)?;
    Ok(usage_directory)
}

#[cfg(native_services_image)]
use native_framework::{native_atomic_file};
