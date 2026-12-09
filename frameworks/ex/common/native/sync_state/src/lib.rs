// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original android-common SyncStateContentProviderHelper, statically used by its APP.
//! Database, transactions and statements remain in the one Framework SQLite owner.
use native_sqlite_runtime_client::{Database, DatabaseError};

/// Original helper has no per-Provider copy of SyncState data or metadata version.
#[derive(Default)]
pub struct SyncStateContentProviderHelper;
impl SyncStateContentProviderHelper {
    /// Original helper constructor; the tables are not inspected until onDatabaseOpened.
    pub fn new() -> Self { Self }
    /// Creates the original two tables. insert's SQLException-only catch belongs to SQLiteDatabase.
    pub fn create_database(&self, database: &Database) -> Result<(), DatabaseError> {
        for sql in ["DROP TABLE IF EXISTS _sync_state",
            concat!("CREATE TABLE _sync_state (_id INTEGER PRIMARY KEY,account_name TEXT NOT NULL,",
                "account_type TEXT NOT NULL,data TEXT,UNIQUE(account_name, account_type));"),
            "DROP TABLE IF EXISTS _sync_state_metadata",
            "CREATE TABLE _sync_state_metadata (version INTEGER);"] {
            database.execute_schema(&sql.encode_utf16().collect::<Vec<_>>())?;
        }
        let values = native_content_values_client::ContentValues::new().map_err(DatabaseError::from_context)?;
        let version: Vec<_> = "version".encode_utf16().collect();
        values.put_long(Some(&version), Some(1)).map_err(DatabaseError::from_context)?;
        database.insert(&"_sync_state_metadata".encode_utf16().collect::<Vec<_>>(), Some(&version), &values)?;
        Ok(())
    }
    /// Original non-empty scalar query. No rows is SQLiteDoneException, not version zero.
    pub fn on_database_opened(&self, database: &Database) -> Result<(), DatabaseError> {
        let version = database.long_for_query(
            &"SELECT version FROM _sync_state_metadata".encode_utf16().collect::<Vec<_>>(), &[])?;
        if version != 1 { self.create_database(database)?; }
        Ok(())
    }
    /// Original syncstate query; the returned object is the same Framework SQLiteCursor.
    pub fn query(&self, database: &Database, projection: &[Option<&[u16]>], selection: Option<&[u16]>,
        arguments: &[Option<&[u16]>], order: Option<&[u16]>)
        -> Result<native_database_cursor_client::Cursor, native_database_cursor_client::CursorError> {
        database.query_ordered(&"_sync_state".encode_utf16().collect::<Vec<_>>(),
            projection, selection, arguments, order)
    }
    /// Original replace with account_name as the nullable empty-map column hack.
    pub fn insert(&self, database: &Database, values: &native_content_values_client::ContentValues)
        -> Result<i64, DatabaseError> {
        database.replace(&"_sync_state".encode_utf16().collect::<Vec<_>>(),
            Some(&"account_name".encode_utf16().collect::<Vec<_>>()), values)
    }
    /// Original delete method; its caller owns any surrounding Provider transaction.
    pub fn delete(&self, database: &Database, selection: Option<&[u16]>, arguments: &[Option<&[u16]>])
        -> Result<i32, DatabaseError> {
        database.delete(&"_sync_state".encode_utf16().collect::<Vec<_>>(), selection, arguments)
    }
    /// Original ContentValues update, not the distinct rowId/Object overload.
    pub fn update(&self, database: &Database, values: &native_content_values_client::ContentValues,
        selection: Option<&[u16]>, arguments: &[Option<&[u16]>]) -> Result<i32, DatabaseError> {
        database.update_content_values(&"_sync_state".encode_utf16().collect::<Vec<_>>(), values, selection, arguments)
    }
    /// Original actual AccountManager Account[] consumer. Account validation and equality
    /// remain in the shared Account owner; accessId does not participate in identity.
    pub fn on_accounts_changed(&self, database: &Database, accounts: &[native_account_sdk::Account])
        -> Result<(), DatabaseError> {
        let name: Vec<_> = "account_name".encode_utf16().collect();
        let kind: Vec<_> = "account_type".encode_utf16().collect();
        let table: Vec<_> = "_sync_state".encode_utf16().collect();
        let mut cursor = database.query(&table, &[&name, &kind], None, &[])?;
        let result = (|| -> Result<(), DatabaseError> {
            while cursor.move_next()? {
                let account_name = cursor.string(0)?;
                let account_type = cursor.string(1)?;
                let account = native_account_sdk::Account::new(account_name.as_deref(), account_type.as_deref())
                    .map_err(DatabaseError::from_context)?;
                if !accounts.contains(&account) {
                    database.delete(&table, Some(&"account_name=? AND account_type=?".encode_utf16().collect::<Vec<_>>()),
                        &[account_name.as_deref(), account_type.as_deref()])?;
                }
            }
            Ok(())
        })();
        cursor.close();
        result
    }
}
