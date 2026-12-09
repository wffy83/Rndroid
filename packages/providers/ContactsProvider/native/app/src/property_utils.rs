// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original contacts.util.PropertyUtils; properties share the helper's real SQLite transaction.
use native_content_values_client::ContentValues;
use native_handler_runtime::CallbackFailure;
use native_sqlite_runtime_client::{Database, DatabaseError};

fn units(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}

pub(crate) fn create_properties_table(database: &Database) -> Result<(), DatabaseError> {
    database.execute_schema(&units(
        "CREATE TABLE properties (property_key TEXT PRIMARY KEY, property_value TEXT );",
    ))
}

pub(crate) fn get_property(
    database: &Database,
    key: Option<&[u16]>,
    default: Option<&[u16]>,
) -> Result<Option<Vec<u16>>, CallbackFailure> {
    let table = units("properties");
    let column = units("property_value");
    let selection = units("property_key=?");
    let cursor = database
        .query_cursor(&table, &[Some(&column)], Some(&selection), &[key], None)
        .map_err(|error| error.into_callback_failure())?;
    let value = (|| {
        if cursor.move_to_first()? {
            cursor.string(0)
        } else {
            Ok(None)
        }
    })();
    // Java finally closes the same Cursor, with a close failure replacing the read failure.
    cursor
        .close()
        .map_err(|error| error.into_callback_failure())?;
    Ok(value
        .map_err(|error| error.into_callback_failure())?
        .or_else(|| default.map(<[u16]>::to_vec)))
}

pub(crate) fn set_property(
    database: &Database,
    key: Option<&[u16]>,
    value: Option<&[u16]>,
) -> Result<(), CallbackFailure> {
    let values = ContentValues::new()?;
    values.put_string(Some(&units("property_key")), key)?;
    values.put_string(Some(&units("property_value")), value)?;
    // replace, not replaceOrThrow/execSQL: the shared Database retains its original
    // SQLException catch/log/-1 channel. This helper intentionally ignores that row ID.
    database
        .replace(&units("properties"), None, &values)
        .map_err(DatabaseError::into_callback_failure)?;
    Ok(())
}
