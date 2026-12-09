// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DeletedContactsTableUtil's original real-time log insert and expiry delete.
use native_content_values_client::ContentValues;
use native_handler_runtime::CallbackFailure;
use native_sqlite_runtime_client::{Database, DatabaseError};
fn units(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}

pub(crate) fn insert(database: &Database, contact_id: i64) -> Result<i64, CallbackFailure> {
    let values = ContentValues::new()?;
    values.put_long(Some(&units("contact_id")), Some(contact_id))?;
    values.put_long(
        Some(&units("contact_deleted_timestamp")),
        Some(native_system_time_client::current_time_millis()),
    )?;
    database
        .insert_with_on_conflict(&units("deleted_contacts"), None, &values, 5)
        .map_err(DatabaseError::into_callback_failure)
}

pub(crate) fn delete_old_logs(database: &Database) -> Result<i32, DatabaseError> {
    // Original ContactsContract.DeletedContacts.DAYS_KEPT is thirty days.
    let time =
        native_system_time_client::current_time_millis().wrapping_sub(1000_i64 * 60 * 60 * 24 * 30);
    let argument = units(&time.to_string());
    database.delete(
        &units("deleted_contacts"),
        Some(&units("contact_deleted_timestamp < ?")),
        &[Some(&argument)],
    )
}
