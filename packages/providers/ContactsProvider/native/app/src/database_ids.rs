// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContactsDatabaseHelper's actual one-argument Statement and MIME-ID methods.
use native_handler_runtime::CallbackFailure;
use native_sqlite_runtime_client::{Database, DatabaseError, DatabaseExceptionClass, Statement};
use std::sync::Mutex;

fn units(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}
fn bind_string(statement: &Statement, value: Option<&[u16]>) -> Result<(), DatabaseError> {
    match value {
        Some(value) => statement.bind_string(1, Some(value)),
        None => statement.bind_null(1),
    }
}

pub(crate) fn query_id_with_one_arg(
    database: &Database,
    sql: &[u16],
    argument: Option<&[u16]>,
) -> Result<i64, DatabaseError> {
    let statement = database.compile_statement(sql)?;
    let result = (|| {
        bind_string(&statement, argument)?;
        match statement.simple_query_for_long() {
            Err(error) if error.exception_class() == DatabaseExceptionClass::SqliteDone => Ok(-1),
            other => other,
        }
    })();
    statement.close();
    result
}

pub(crate) fn insert_with_one_arg(
    database: &Database,
    sql: &[u16],
    argument: Option<&[u16]>,
) -> Result<i64, DatabaseError> {
    let statement = database.compile_statement(sql)?;
    let result = (|| {
        bind_string(&statement, argument)?;
        match statement.execute_insert() {
            Err(error) if error.exception_class() == DatabaseExceptionClass::SqliteConstraint => {
                Ok(-1)
            }
            other => other,
        }
    })();
    statement.close();
    result
}

#[allow(dead_code)] // Original package mutation lookup, not a startup issuer.
pub(crate) fn package_id(
    database: &Database,
    package: Option<&[u16]>,
) -> Result<i64, DatabaseError> {
    let query = units("SELECT _id FROM packages WHERE package=?");
    let id = query_id_with_one_arg(database, &query, package)?;
    if id >= 0 {
        return Ok(id);
    }
    let id = insert_with_one_arg(
        database,
        &units("INSERT INTO packages(package) VALUES (?)"),
        package,
    )?;
    if id >= 0 {
        return Ok(id);
    }
    // Original retry after a concurrent insert, not an APP-generated ID/cache.
    query_id_with_one_arg(database, &query, package)
}

// The original field is a private ArrayMap<String,Long>. It never escapes this
// APP. This native field keeps the same signed UTF-16 hash/collision order and
// partial writes; no Framework map layout, secondary cache or authority is copied.
#[derive(Default)]
pub(crate) struct CommonMimeTypes(Mutex<Vec<(Vec<u16>, i64)>>);
const COMMON: &[&str] = &[
    "vnd.android.cursor.item/email_v2",
    "vnd.android.cursor.item/im",
    "vnd.android.cursor.item/nickname",
    "vnd.android.cursor.item/organization",
    "vnd.android.cursor.item/phone_v2",
    "vnd.android.cursor.item/sip_address",
    "vnd.android.cursor.item/name",
    "vnd.android.cursor.item/postal-address_v2",
    "vnd.android.cursor.item/identity",
    "vnd.android.cursor.item/photo",
    "vnd.android.cursor.item/group_membership",
    "vnd.android.cursor.item/note",
    "vnd.android.cursor.item/contact_event",
    "vnd.android.cursor.item/website",
    "vnd.android.cursor.item/relation",
    "vnd.com.google.cursor.item/contact_misc",
];
fn hash(value: &[u16]) -> i32 {
    value.iter().fold(0_i32, |value, unit| {
        value.wrapping_mul(31).wrapping_add(i32::from(*unit))
    })
}
impl CommonMimeTypes {
    pub(crate) fn populate(&self, database: &Database) -> Result<(), CallbackFailure> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        for mime_type in COMMON {
            let key = units(mime_type);
            let id = self.insert(database, Some(&key))?;
            let mut map = self
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some((_, previous)) = map.iter_mut().find(|(stored, _)| *stored == key) {
                *previous = id;
            } else {
                let key_hash = hash(&key);
                let index = map
                    .iter()
                    .position(|(stored, _)| hash(stored) > key_hash)
                    .unwrap_or(map.len());
                map.insert(index, (key, id));
            }
        }
        Ok(())
    }

    pub(crate) fn lookup(
        &self,
        database: &Database,
        mime_type: Option<&[u16]>,
    ) -> Result<i64, CallbackFailure> {
        let cached = {
            let map = self
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            map.iter()
                .find(|(key, _)| Some(key.as_slice()) == mime_type)
                .map(|(_, value)| *value)
        };
        if let Some(id) = cached {
            return Ok(id);
        }
        let id = query_id_with_one_arg(
            database,
            &units("SELECT _id FROM mimetypes WHERE mimetype=?"),
            mime_type,
        )
        .map_err(DatabaseError::into_callback_failure)?;
        if id < 0 {
            let mut message = units("Mimetype ");
            message.extend_from_slice(mime_type.unwrap_or(&[110, 117, 108, 108]));
            message.extend(units(" not found in the MIMETYPES table"));
            native_log_output::error_nullable(
                native_log_output::MAIN,
                Some(&units("ContactsDatabaseHelper")),
                Some(&message),
            )?;
        }
        Ok(id)
    }

    pub(crate) fn insert(
        &self,
        database: &Database,
        mime_type: Option<&[u16]>,
    ) -> Result<i64, CallbackFailure> {
        let id = insert_with_one_arg(
            database,
            &units("INSERT INTO mimetypes(mimetype) VALUES (?)"),
            mime_type,
        )
        .map_err(DatabaseError::into_callback_failure)?;
        if id >= 0 {
            return Ok(id);
        }
        self.lookup(database, mime_type)
    }

    pub(crate) fn get_or_insert(
        &self,
        database: &Database,
        mime_type: Option<&[u16]>,
    ) -> Result<i64, CallbackFailure> {
        let id = self.lookup(database, mime_type)?;
        if id < 0 {
            self.insert(database, mime_type)
        } else {
            Ok(id)
        }
    }
}
