// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The reached ContactsDatabaseHelper.onOpen body. All arguments are the SAME
//! concrete Contacts/Profile helper's fields, not a second database/cache owner.
use native_handler_runtime::CallbackFailure;
use native_sqlite_runtime_client::{Database, DatabaseError};
use native_sync_state_helper::SyncStateContentProviderHelper;
use std::sync::atomic::AtomicI64;

pub(crate) fn on_open(
    database: &Database,
    database_name: &[u16],
    common_mime_types: &super::database_ids::CommonMimeTypes,
    sync_state: &SyncStateContentProviderHelper,
    creation_time: &AtomicI64,
    profile: bool,
) -> Result<(), CallbackFailure> {
    let mut message: Vec<_> = "WAL enabled for ".encode_utf16().collect();
    message.extend_from_slice(database_name);
    message.extend(": ".encode_utf16());
    let enabled = database
        .is_write_ahead_logging_enabled()
        .map_err(DatabaseError::into_callback_failure)?;
    message.extend(if enabled { "true" } else { "false" }.encode_utf16());
    native_log_output::debug_nullable(
        native_log_output::MAIN,
        Some(&"ContactsDatabaseHelper".encode_utf16().collect::<Vec<_>>()),
        Some(&message),
    )?;
    common_mime_types.populate(database)?;
    sync_state
        .on_database_opened(database)
        .map_err(DatabaseError::into_callback_failure)?;
    database
        .exec_sql(
            &"DELETE FROM presence;".encode_utf16().collect::<Vec<_>>(),
            &[],
        )
        .map_err(DatabaseError::into_callback_failure)?;
    database
        .exec_sql(
            &"DELETE FROM agg_presence;"
                .encode_utf16()
                .collect::<Vec<_>>(),
            &[],
        )
        .map_err(DatabaseError::into_callback_failure)?;
    if !profile {
        // The concrete Profile override is empty, not a nullable creation time
        // or a second copy of the main DB's timestamp property.
        super::database_creation_time::load(database, creation_time)?;
    }
    Ok(())
}

pub(crate) fn on_before_delete(database: &Database) -> Result<(), CallbackFailure> {
    let version = database
        .version()
        .map_err(DatabaseError::into_callback_failure)?;
    // The base method really uses DATABASE_NAME=contacts2.db even for its
    // Profile subclass; do not substitute getDatabaseName in this diagnostic.
    let message: Vec<_> = format!(
        "Database version {version} for contacts2.db is no longer supported. Data will be lost on upgrading to 1604"
    )
    .encode_utf16()
    .collect();
    native_log_output::warning_nullable(
        native_log_output::MAIN,
        Some(&"ContactsDatabaseHelper".encode_utf16().collect::<Vec<_>>()),
        Some(&message),
    )?;
    Ok(())
}
