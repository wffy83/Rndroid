// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContactsDatabaseHelper's original creation-time field writes/read recovery.
//! The Profile override does not invoke these methods.
use native_handler_runtime::CallbackFailure;
use native_sqlite_runtime_client::Database;
use std::sync::atomic::{AtomicI64, Ordering};

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}
fn warning(message: &[u16]) -> Result<(), CallbackFailure> {
    native_log_output::warning_nullable(
        native_log_output::MAIN,
        Some(&units("ContactsDatabaseHelper")),
        Some(message),
    )?;
    Ok(())
}

pub(crate) fn set(database: &Database, field: &AtomicI64) -> Result<(), CallbackFailure> {
    let time = native_system_time_client::current_time_millis();
    field.store(time, Ordering::SeqCst);
    super::property_utils::set_property(
        database,
        Some(&units("database_time_created")),
        Some(&units(&time.to_string())),
    )
}

pub(crate) fn load(database: &Database, field: &AtomicI64) -> Result<(), CallbackFailure> {
    field.store(0, Ordering::SeqCst);
    let timestamp = super::property_utils::get_property(
        database,
        Some(&units("database_time_created")),
        Some(&[]),
    )?;
    if let Some(timestamp) = timestamp
        .as_deref()
        .filter(|timestamp| !timestamp.is_empty())
    {
        match native_long_sdk::parse_long(Some(timestamp)) {
            Ok(time) => field.store(time, Ordering::SeqCst),
            Err(error)
                if native_throwable_sdk::has_catch_membership(
                    &error,
                    native_throwable_sdk::CatchMembership::NumberFormat,
                ) =>
            {
                let mut message = units("Failed to parse timestamp: ");
                message.extend_from_slice(timestamp);
                warning(&message)?;
            }
            Err(error) => return Err(error),
        }
    }
    if super::task_scheduler::verbose_logging() {
        native_log_output::verbose_nullable(
            native_log_output::MAIN,
            Some(&units("ContactsDatabaseHelper")),
            Some(&units(&format!(
                "Open: creation time={}",
                field.load(Ordering::SeqCst)
            ))),
        )?;
    }
    if field.load(Ordering::SeqCst) == 0 {
        warning(&units("Unable to load creating time; resetting."))?;
        set(database, field)?;
    }
    Ok(())
}
