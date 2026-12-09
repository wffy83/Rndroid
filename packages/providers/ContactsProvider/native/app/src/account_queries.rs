// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The selected ContactsDatabaseHelper account queries and bound statements.
//! These consume the real shared SQLiteCursor/Statement, never restored-data
//! assumptions about missing accounts or an APP-side SQL engine.
use super::account_with_data_set::AccountWithDataSet;
use super::contacts_database::ContactsDatabaseHelper;
use native_database_cursor_client::CursorError;
use native_handler_runtime::CallbackFailure;
use native_sqlite_runtime_client::{Database, DatabaseError, DatabaseExceptionClass, Statement};

fn units(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}
fn bind(statement: &Statement, index: i32, value: Option<&[u16]>) -> Result<(), DatabaseError> {
    match value {
        Some(value) => statement.bind_string(index, Some(value)),
        None => statement.bind_null(index),
    }
}

pub(crate) fn all_accounts(
    database: &Database,
) -> Result<Vec<AccountWithDataSet>, CallbackFailure> {
    let mut result = Vec::<AccountWithDataSet>::new();
    let cursor = database
        .raw_query(
            &units("SELECT DISTINCT _id,account_name,account_type,data_set FROM accounts"),
            None,
        )
        .map_err(CursorError::into_callback_failure)?;
    let body: Result<(), CallbackFailure> = (|| {
        while cursor
            .move_to_next()
            .map_err(CursorError::into_callback_failure)?
        {
            let name = cursor
                .string(1)
                .map_err(CursorError::into_callback_failure)?;
            let account_type = cursor
                .string(2)
                .map_err(CursorError::into_callback_failure)?;
            let data_set = cursor
                .string(3)
                .map_err(CursorError::into_callback_failure)?;
            let account = AccountWithDataSet::new(
                name.as_deref(),
                account_type.as_deref(),
                data_set.as_deref(),
            )?;
            if !result.contains(&account) {
                let index = result
                    .iter()
                    .position(|other| other.java_hash_code() > account.java_hash_code())
                    .unwrap_or(result.len());
                result.insert(index, account);
            }
        }
        Ok(())
    })();
    cursor.close().map_err(CursorError::into_callback_failure)?;
    body?;
    Ok(result)
}

// This private record is the projection consumed only by inSimAccounts in this
// APP, not a replacement public Parcelable/creator. The original SimAccount
// constructor (ContactsContract.java8541) only assigns these immutable fields;
// no validation, service state or Android exception behavior is bypassed here.
pub(crate) struct SimAccountFields {
    pub(crate) name: Option<Vec<u16>>,
    pub(crate) account_type: Option<Vec<u16>>,
    #[allow(dead_code)] // Original SimAccount snapshot; current matching uses name/type only.
    pub(crate) slot_index: i32,
    #[allow(dead_code)]
    pub(crate) ef_type: i32,
}

pub(crate) fn all_sim_accounts(
    database: &Database,
) -> Result<Vec<SimAccountFields>, CallbackFailure> {
    let mut result = Vec::new();
    let cursor = database
        .raw_query(
            &units("SELECT DISTINCT _id,account_name,account_type,sim_slot_index,sim_ef_type FROM accounts"),
            None,
        )
        .map_err(CursorError::into_callback_failure)?;
    let body: Result<(), CallbackFailure> = (|| {
        while cursor
            .move_to_next()
            .map_err(CursorError::into_callback_failure)?
        {
            if cursor
                .is_null(3)
                .map_err(CursorError::into_callback_failure)?
                || cursor
                    .is_null(4)
                    .map_err(CursorError::into_callback_failure)?
            {
                continue;
            }
            let slot_index = cursor.int(3).map_err(CursorError::into_callback_failure)?;
            let ef_type = cursor.int(4).map_err(CursorError::into_callback_failure)?;
            // Original getValidEfTypes creates the three immutable EF constants
            // (ADN/SDN/FDN), not a phone-service query or a device slot guess.
            if slot_index < 0 || ![1, 3, 2].contains(&ef_type) {
                continue;
            }
            let name = cursor
                .string(1)
                .map_err(CursorError::into_callback_failure)?;
            let account_type = cursor
                .string(2)
                .map_err(CursorError::into_callback_failure)?;
            result.push(SimAccountFields {
                name,
                account_type,
                slot_index,
                ef_type,
            });
        }
        Ok(())
    })();
    cursor.close().map_err(CursorError::into_callback_failure)?;
    body?;
    Ok(result)
}

pub(crate) fn account_id_or_null(
    helper: &ContactsDatabaseHelper,
    account: Option<&AccountWithDataSet>,
) -> Result<Option<i64>, CallbackFailure> {
    let account = match account {
        Some(account) => account,
        None => AccountWithDataSet::local()?,
    };
    let statement = helper
        .writable()
        .map_err(DatabaseError::into_callback_failure)?
        .compile_statement(&units(concat!(
            "SELECT _id FROM accounts WHERE ",
            "((?1 IS NULL AND account_name IS NULL) OR (account_name=?1)) AND ",
            "((?2 IS NULL AND account_type IS NULL) OR (account_type=?2)) AND ",
            "((?3 IS NULL AND data_set IS NULL) OR (data_set=?3))"
        )))
        .map_err(DatabaseError::into_callback_failure)?;
    let body = (|| {
        bind(&statement, 1, account.name())?;
        bind(&statement, 2, account.account_type())?;
        bind(&statement, 3, account.data_set())?;
        match statement.simple_query_for_long() {
            Err(error) if error.exception_class() == DatabaseExceptionClass::SqliteDone => Ok(None),
            result => result.map(Some),
        }
    })();
    statement.close();
    body.map_err(DatabaseError::into_callback_failure)
}

#[allow(dead_code)] // Retained original transaction helper, not a startup mutation entry.
pub(crate) fn get_or_create_in_transaction(
    helper: &ContactsDatabaseHelper,
    account: Option<&AccountWithDataSet>,
) -> Result<i64, CallbackFailure> {
    let account = match account {
        Some(account) => account,
        None => AccountWithDataSet::local()?,
    };
    if let Some(id) = account_id_or_null(helper, Some(account))? {
        return Ok(id);
    }
    // Preserve the original second getWritableDatabase call and statement
    // scope after the lookup, not a cached cursor/statement or APP identifier.
    let statement = helper
        .writable()
        .map_err(DatabaseError::into_callback_failure)?
        .compile_statement(&units(
            "INSERT INTO accounts (account_name, account_type, data_set) VALUES (?, ?, ?)",
        ))
        .map_err(DatabaseError::into_callback_failure)?;
    let body = (|| {
        bind(&statement, 1, account.name())?;
        bind(&statement, 2, account.account_type())?;
        bind(&statement, 3, account.data_set())?;
        statement.execute_insert()
    })();
    statement.close();
    body.map_err(DatabaseError::into_callback_failure)
}
