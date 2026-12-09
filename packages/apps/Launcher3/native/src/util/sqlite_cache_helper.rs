// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SQLiteCacheHelper/MySQLiteOpenHelper cache-table operations.
//! The shared Framework owns the actual helper/database/session, while this
//! original APP utility owns ignore-writes and its subclass table callback.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_database_cursor_client::{Cursor, CursorError};
use native_handler_runtime::CallbackFailure;
use native_sqlite_runtime_client::{Database, DatabaseError, DatabaseExceptionClass,
    OpenHelper, OpenHelperCallbacks, OpenParamsBuilder, WalMode};
use std::sync::atomic::{AtomicBool, Ordering};

pub type CreateTable = fn(&Database) -> Result<(), DatabaseError>;
/// Original query failure and the actual SQLiteException producer fact. The
/// checked query/iteration catch must not infer membership from an error string
/// or lose its typed database/cursor fact at the APP boundary.
pub struct CacheQueryFailure { sqlite: bool, original: CallbackFailure }
impl CacheQueryFailure {
    pub fn from_original(original: CallbackFailure) -> Self {
        let sqlite = matches!(native_throwable_sdk::catch_membership(&original),
            Some(native_throwable_sdk::CatchMembership::DatabaseException(class))
                if DatabaseExceptionClass::try_from_abi(i32::from(class))
                    .map_or(false, DatabaseExceptionClass::is_sqlite_exception));
        Self { sqlite, original }
    }
    pub fn from_database(cause: DatabaseError) -> Self {
        Self { sqlite: cause.is_sqlite(), original: cause.into_callback_failure() }
    }
    pub fn from_cursor(cause: CursorError) -> Self {
        Self { sqlite: cause.is_sqlite_exception(), original: cause.into_callback_failure() }
    }
    pub fn is_sqlite(&self) -> bool { self.sqlite }
    pub fn into_callback_failure(self) -> CallbackFailure { self.original }
}
pub struct SQLiteCacheHelper {
    table: Vec<u16>,
    helper: OpenHelper,
    ignore_writes: AtomicBool,
    create_table: CreateTable,
}
impl SQLiteCacheHelper {
    pub fn new(context: InwardApplicationContext, name: Option<&[u16]>, version: i32,
        table: &str, create_table: CreateTable) -> Result<Self, CallbackFailure> {
        let name = name.ok_or_else(|| CallbackFailure::new(UnpairedMemoryCacheHelper))?;
        let table = table.to_utf16_vec();
        let helper = OpenHelper::new_with_source(name, version, WalMode::Default, -1,
            CacheCallbacks { context: context.clone(), table: table.clone(), create_table },
            Some(context.source_binding().reference())).map_err(DatabaseError::into_callback_failure)?;
        if !crate::utilities::Utilities::get()?.atleast_p {
            return Err(CallbackFailure::new(UnpairedPrePCacheHelper));
        }
        let mut builder = OpenParamsBuilder::new();
        builder.add_open_flags(0x10);
        helper.set_open_params(Some(&builder.build())).map_err(DatabaseError::into_callback_failure)?;
        Ok(Self { table, helper, ignore_writes: AtomicBool::new(false), create_table })
    }
    pub fn query(&self, columns: &[Option<&[u16]>], selection: Option<&[u16]>,
        arguments: &[Option<&[u16]>]) -> Result<Cursor, CacheQueryFailure> {
        let database = self.helper.readable().map_err(CacheQueryFailure::from_database)?;
        database.query_cursor(&self.table, columns, selection, arguments, None)
            .map_err(CacheQueryFailure::from_cursor)
    }
    pub fn delete(&self, selection: Option<&[u16]>, arguments: &[Option<&[u16]>])
        -> Result<(), CallbackFailure> {
        if self.ignore_writes.load(Ordering::Relaxed) { return Ok(()); }
        let result = self.helper.writable().and_then(|database|
            database.delete(&self.table, selection, arguments)).map(|_| ());
        self.finish_write(result)
    }
    pub fn insert_or_replace(&self, values: &native_content_values_client::ContentValues)
        -> Result<(), CallbackFailure> {
        if self.ignore_writes.load(Ordering::Relaxed) { return Ok(()); }
        let result = self.helper.writable().and_then(|database|
            database.insert_with_on_conflict(&self.table, None, values, 5)).map(|_| ());
        self.finish_write(result)
    }
    fn finish_write(&self, result: Result<(), DatabaseError>) -> Result<(), CallbackFailure> {
        let Err(cause) = result else { return Ok(()); };
        let full = cause.exception_class() == DatabaseExceptionClass::SqliteFull;
        if !full && !cause.is_sqlite() { return Err(cause.into_callback_failure()); }
        let original = cause.into_callback_failure();
        // A producer without an original Throwable readout remains an explicit
        // unpaired error; never format its text into a fake caught SQLException.
        let Some(throwable) = native_throwable_sdk::failure_throwable(&original) else { return Err(original); };
        let tag = "SQLiteCacheHelper".to_utf16_vec();
        if full {
            native_log_output::write_failure_throwable(native_log_output::MAIN, 6, &tag,
                &"Disk full, all write operations will be ignored".to_utf16_vec(), &throwable)?;
            // Original logging occurs BEFORE the field mutation.
            self.ignore_writes.store(true, Ordering::Relaxed);
        } else {
            native_log_output::write_failure_throwable(native_log_output::MAIN, 3, &tag,
                &"Ignoring sqlite exception".to_utf16_vec(), &throwable)?;
        }
        Ok(())
    }
    pub fn clear(&self) -> Result<(), CallbackFailure> {
        let result = self.helper.writable().and_then(|database|
            clear_db(&database, &self.table, self.create_table));
        result.map_err(DatabaseError::into_callback_failure)
    }
    pub fn close(&self) -> Result<(), CallbackFailure> {
        self.helper.close().map_err(DatabaseError::into_callback_failure)
    }
}
struct CacheCallbacks {
    context: InwardApplicationContext,
    table: Vec<u16>,
    create_table: CreateTable,
}
impl OpenHelperCallbacks for CacheCallbacks {
    fn database_path(&self, name: &[u16]) -> Result<Vec<u16>, DatabaseError> {
        let application = self.context.rooted().map_err(DatabaseError::from_context)?;
        Context::from(&application).database_path(name)
            .map(|path| path.as_utf16().to_vec())
            .map_err(|cause| DatabaseError::from_context(cause.into_callback_failure()))
    }
    fn on_create(&self, database: &Database) -> Result<(), DatabaseError> {
        (self.create_table)(database)
    }
    fn on_upgrade(&self, database: &Database, old: i32, new: i32) -> Result<(), DatabaseError> {
        if old != new { clear_db(database, &self.table, self.create_table) } else { Ok(()) }
    }
    fn on_downgrade(&self, database: &Database, old: i32, new: i32) -> Result<(), DatabaseError> {
        if old != new { clear_db(database, &self.table, self.create_table) } else { Ok(()) }
    }
}
fn clear_db(database: &Database, table: &[u16], create_table: CreateTable) -> Result<(), DatabaseError> {
    let mut sql = "DROP TABLE IF EXISTS ".to_utf16_vec();
    sql.extend_from_slice(table);
    database.exec_sql(&sql, &[])?;
    create_table(database)
}
#[derive(Debug)]
struct UnpairedMemoryCacheHelper;
impl std::fmt::Display for UnpairedMemoryCacheHelper {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Unpaired: null-name SQLiteCacheHelper outside normal named IconDB")
    }
}
impl std::error::Error for UnpairedMemoryCacheHelper {}
#[derive(Debug)]
struct UnpairedPrePCacheHelper;
impl std::fmt::Display for UnpairedPrePCacheHelper {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Unpaired: pre-P SQLiteCacheHelper NoLocalContext")
    }
}
impl std::error::Error for UnpairedPrePCacheHelper {}
