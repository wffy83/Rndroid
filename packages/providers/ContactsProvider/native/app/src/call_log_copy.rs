// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! CallLogProvider's reached copyEntriesFromCursor and last-sync properties.
//! Reads the actual returned Cursor and writes its same-row ContentValues; no
//! APP-side cursor, materialized SQL rows or inferred field types are introduced.
use super::call_log_database::CallLogDatabaseHelper;
use native_content_values_client::ContentValues;
use native_database_cursor_client::{Cursor, CursorError};
use native_handler_runtime::CallbackFailure;
use native_sqlite_runtime_client::DatabaseError;

fn units(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}
fn last_sync_property(shadow: bool) -> &'static str {
    if shadow {
        "call_log_last_synced_for_shadow"
    } else {
        "call_log_last_synced"
    }
}
fn number_format(error: &CallbackFailure) -> bool {
    native_throwable_sdk::has_catch_membership(
        error,
        native_throwable_sdk::CatchMembership::NumberFormat,
    )
}

pub(crate) fn last_sync_time(
    helper: &CallLogDatabaseHelper,
    shadow: bool,
) -> Result<i64, CallbackFailure> {
    // getProperty is in the original try, not before the NumberFormat catch.
    let value = (|| {
        let text = helper.property(Some(&units(last_sync_property(shadow))), Some(&units("0")))?;
        native_long_sdk::parse_long(text.as_deref())
    })();
    match value {
        Err(error) if number_format(&error) => Ok(0),
        other => other,
    }
}

fn copy_row(cursor: &Cursor, values: &ContentValues) -> Result<(), CallbackFailure> {
    // DatabaseUtils.cursorRowToContentValues: actual getColumnNames happens
    // anew for every row; only BLOB uses getBlob, every other type uses getString.
    let names = cursor
        .column_names()
        .map_err(CursorError::into_callback_failure)?;
    for (index, name) in names.iter().enumerate() {
        let index = index as i32;
        if cursor
            .field_type(index)
            .map_err(CursorError::into_callback_failure)?
            == 4
        {
            let value = cursor
                .blob(index)
                .map_err(CursorError::into_callback_failure)?;
            values.put_byte_array(name.as_deref(), value.as_deref())?;
        } else {
            let value = cursor
                .string(index)
                .map_err(CursorError::into_callback_failure)?;
            values.put_string(name.as_deref(), value.as_deref())?;
        }
    }
    Ok(())
}

pub(crate) fn copy_entries_from_cursor(
    helper: &CallLogDatabaseHelper,
    cursor: &Cursor,
    last_sync_time: i64,
    shadow: bool,
) -> Result<i64, CallbackFailure> {
    let mut latest_timestamp = 0;
    let values = ContentValues::new()?;
    let database = helper
        .writable()
        .map_err(DatabaseError::into_callback_failure)?;
    database
        .begin_transaction()
        .map_err(DatabaseError::into_callback_failure)?;
    let result = (|| {
        cursor
            .move_to_position(-1)
            .map_err(CursorError::into_callback_failure)?;
        while cursor
            .move_to_next()
            .map_err(CursorError::into_callback_failure)?
        {
            values.clear()?;
            copy_row(cursor, &values)?;
            let start_time = values.get_as_string(Some(&units("date")))?;
            let number = values.get_as_string(Some(&units("number")))?;
            let (Some(start_time), Some(number)) = (start_time, number) else {
                continue;
            };
            if cursor
                .is_last()
                .map_err(CursorError::into_callback_failure)?
            {
                match native_long_sdk::parse_long(Some(&start_time)) {
                    Ok(timestamp) => latest_timestamp = timestamp,
                    Err(error) if number_format(&error) => {
                        let mut message =
                            units("Call log entry does not contain valid start time: ");
                        message.extend_from_slice(&start_time);
                        native_log_output::error_nullable(
                            native_log_output::MAIN,
                            Some(&units("CallLogProvider")),
                            Some(&message),
                        )?;
                    }
                    Err(error) => return Err(error),
                }
            }
            if database
                .long_for_query(
                    &units("select count(*) from calls where date = ? AND number = ?"),
                    &[Some(&start_time), Some(&number)],
                )
                .map_err(DatabaseError::into_callback_failure)?
                > 0
            {
                continue;
            }
            // SQLiteDatabase.insert, unlike insertOrThrow, owns the original
            // SQLException log/-1 path; this caller does not add another catch.
            database
                .insert(&units("calls"), None, &values)
                .map_err(DatabaseError::into_callback_failure)?;
        }
        if latest_timestamp > last_sync_time {
            helper.set_property(
                Some(&units(last_sync_property(shadow))),
                Some(&units(&latest_timestamp.to_string())),
            )?;
        }
        database
            .set_transaction_successful()
            .map_err(DatabaseError::into_callback_failure)?;
        Ok(latest_timestamp)
    })();
    // Original finally ends the transaction before returning or propagating
    // the body error. Cursor.close belongs to syncEntriesFrom outside this body.
    database
        .end_transaction()
        .map_err(DatabaseError::into_callback_failure)?;
    result
}
