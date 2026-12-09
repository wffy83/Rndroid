// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Reached ContactsTableUtil timestamp/delete operations on the SAME database.
use native_content_values_client::ContentValues;
use native_handler_runtime::CallbackFailure;
use native_sqlite_runtime_client::{Database, DatabaseError};
fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

pub(crate) fn update_last_by_contact_id(
    database: &Database,
    contact_id: i64,
) -> Result<(), CallbackFailure> {
    let values = ContentValues::new()?;
    values.put_long(
        Some(&units("contact_last_updated_timestamp")),
        Some(native_system_time_client::current_time_millis()),
    )?;
    database
        .update_content_values(
            &units("contacts"),
            &values,
            Some(&units("_id = ?")),
            &[Some(&units(&contact_id.to_string()))],
        )
        .map_err(DatabaseError::into_callback_failure)?;
    Ok(())
}

/// `raw_contact_ids` is the actual original Set iteration order, captured by its
/// caller without mutation; only Long values reach this non-bound SQL list.
#[allow(dead_code)] // Original nonempty contact mutation helper, not reached by selected startup.
pub(crate) fn update_last_by_raw_contact_ids(
    database: &Database,
    raw_contact_ids: &[i64],
) -> Result<(), DatabaseError> {
    if raw_contact_ids.is_empty() {
        return Ok(());
    }
    let time = native_system_time_client::current_time_millis();
    let ids = raw_contact_ids
        .iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!(
        concat!(
            "UPDATE contacts SET contact_last_updated_timestamp = {}",
            " WHERE _id IN (   SELECT contact_id  FROM raw_contacts  WHERE _id IN ({}) )"
        ),
        time, ids
    );
    database.exec_sql(&units(&sql), &[])
}

pub(crate) fn delete_contact(database: &Database, contact_id: i64) -> Result<i32, CallbackFailure> {
    super::deleted_contacts::insert(database, contact_id)?;
    database
        .delete(
            &units("contacts"),
            Some(&units("_id = ?")),
            &[Some(&units(&contact_id.to_string()))],
        )
        .map_err(DatabaseError::into_callback_failure)
}

#[allow(dead_code)] // Original nonempty orphan mutation helper remains outside this batch.
pub(crate) fn delete_contact_if_singleton(
    database: &Database,
    raw_contact_id: i64,
) -> Result<i32, CallbackFailure> {
    let cursor = database
        .raw_query(
            &units(concat!(
                "select contact_id, count(1) from raw_contacts where contact_id =",
                "  (select contact_id   from raw_contacts   where _id = ?) group by contact_id"
            )),
            Some(&[Some(&units(&raw_contact_id.to_string()))]),
        )
        .map_err(|error| error.into_callback_failure())?;
    let result = (|| {
        if cursor
            .move_to_next()
            .map_err(|error| error.into_callback_failure())?
        {
            let contact_id = cursor
                .long(0)
                .map_err(|error| error.into_callback_failure())?;
            let count = cursor
                .long(1)
                .map_err(|error| error.into_callback_failure())?;
            if count == 1 {
                return delete_contact(database, contact_id);
            }
        }
        Ok(0)
    })();
    // This is the Cursor overload of MoreCloseables.closeQuietly, which merely
    // null-checks and closes. Only its AssetFileDescriptor overload catches IO.
    cursor
        .close()
        .map_err(|error| error.into_callback_failure())?;
    result
}
