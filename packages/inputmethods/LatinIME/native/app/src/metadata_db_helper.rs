// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DictionaryPack MetadataDbHelper. Its per-client APP singleton map
//! retains the first real Context; all database/pool/statement/cursor state stays
//! in the shared Framework SQLite owners.
use super::dictionary_pack_context::DictionaryPackContext;
use native_sqlite_runtime_client::{Database, DatabaseError, InsertValue,
    OpenHelper, OpenHelperCallbacks, WalMode};
use native_content_values_client::ContentValues;
use native_database_cursor_client::{Cursor, CursorError};
use native_handler_runtime::CallbackFailure;
use once_cell::sync::Lazy;
use parking_lot::ReentrantMutex;
use std::{cell::RefCell, collections::BTreeMap, sync::Arc};

pub(crate) const METADATA_TABLE: &str = "pendingUpdates";
pub(crate) const CLIENT_TABLE: &str = "clients";
pub(crate) const STATUS_AVAILABLE: i32 = 1;
pub(crate) const STATUS_INSTALLED: i32 = 3;
pub(crate) const STATUS_DELETING: i32 = 5;
pub(crate) const METADATA_COLUMNS: [&str; 16] = ["pendingid", "type", "status", "id", "locale",
    "description", "filename", "url", "date", "checksum", "filesize", "version",
    "formatversion", "flags", "rawChecksum", "remainingRetries"];

const METADATA_CREATE: &str = "CREATE TABLE pendingUpdates (pendingid INTEGER, type INTEGER, status INTEGER, id TEXT, locale TEXT, description TEXT, filename TEXT, url TEXT, date INTEGER, checksum TEXT, filesize INTEGER, version INTEGER,formatversion INTEGER, flags INTEGER, rawChecksum TEXT,remainingRetries INTEGER, PRIMARY KEY (id,version));";
const CLIENT_CREATE: &str = "CREATE TABLE IF NOT EXISTS clients (clientid TEXT, uri TEXT, additionalid TEXT, lastupdate INTEGER NOT NULL DEFAULT 0, pendingid INTEGER, flags INTEGER, PRIMARY KEY (clientid));";
const TAG: &str = "MetadataDbHelper";

fn units(value: &str) -> Vec<u16> { value.encode_utf16().collect() }
fn sql(database: &Database, statement: &str) -> Result<(), DatabaseError> {
    database.execute_schema(&units(statement))
}

struct Schema {
    context: DictionaryPackContext,
    client_id: Vec<u16>,
}
impl Schema {
    fn create_client_table(&self, database: &Database) -> Result<(), DatabaseError> {
        if !self.client_id.is_empty() { return Ok(()); }
        sql(database, CLIENT_CREATE)?;
        // Original resource lookup follows CREATE, even if the packaged default
        // is empty. An empty real value prevents only this initial insertion.
        let uri = self.context.resource_string(super::resource_ids::DEFAULT_METADATA_URI)
            .map_err(DatabaseError::from_context)?;
        if !uri.is_empty() {
            let id = units("clientid");
            let uri_key = units("uri");
            let pending = units("pendingid");
            let _ = database.insert_text_integer(&units(CLIENT_TABLE), &[
                (&id, InsertValue::Text(&[])),
                (&uri_key, InsertValue::Text(&uri)),
                (&pending, InsertValue::Integer(-1)),
            ])?;
        }
        Ok(())
    }
    fn add_column_unless_present(database: &Database, column: &str, kind: &str)
        -> Result<(), DatabaseError> {
        // Original execSQL SELECT LIMIT 0 probes the shared SQLite engine. Only
        // its actual SQLiteException is caught; unknown/callback failures escape.
        match sql(database, &format!("SELECT {column} FROM pendingUpdates LIMIT 0;")) {
            Ok(()) => Ok(()),
            Err(error) if error.is_sqlite() => {
                native_log_output::info_nullable(native_log_output::MAIN, Some(&units(TAG)),
                    Some(&units(&format!("No {column} column : creating it"))))
                    .map_err(DatabaseError::from_context)?;
                sql(database, &format!("ALTER TABLE pendingUpdates ADD COLUMN {column} {kind};"))
            }
            Err(error) => Err(error),
        }
    }
}
impl OpenHelperCallbacks for Schema {
    fn database_path(&self, name: &[u16]) -> Result<Vec<u16>, DatabaseError> {
        self.context.database_path(name).map_err(DatabaseError::from_context)
    }
    fn on_create(&self, database: &Database) -> Result<(), DatabaseError> {
        sql(database, METADATA_CREATE)?;
        self.create_client_table(database)
    }
    fn on_upgrade(&self, database: &Database, old: i32, new: i32) -> Result<(), DatabaseError> {
        if old == 3 && (6..=16).contains(&new) {
            if self.client_id.is_empty() { self.create_client_table(database)?; }
        } else if (7..=16).contains(&new) {
            sql(database, "DROP TABLE IF EXISTS clients")?;
            if self.client_id.is_empty() { self.create_client_table(database)?; }
        } else {
            sql(database, "DROP TABLE IF EXISTS pendingUpdates")?;
            sql(database, "DROP TABLE IF EXISTS clients")?;
            self.on_create(database)?;
        }
        Self::add_column_unless_present(database, "rawChecksum", "TEXT")?;
        Self::add_column_unless_present(database, "remainingRetries", "INTEGER DEFAULT 2")
    }
    fn on_downgrade(&self, database: &Database, old: i32, new: i32) -> Result<(), DatabaseError> {
        if old <= new {
            native_log_output::error_nullable(native_log_output::MAIN, Some(&units(TAG)),
                Some(&units(&format!("onDowngrade database but new version is higher? {old} <= {new}"))))
                .map_err(DatabaseError::from_context)?;
        }
        sql(database, "DROP TABLE IF EXISTS pendingUpdates")?;
        sql(database, "DROP TABLE IF EXISTS clients")?;
        self.on_create(database)
    }
}

pub(crate) struct MetadataDbHelper { helper: OpenHelper }
type Helpers = ReentrantMutex<RefCell<BTreeMap<Vec<u16>, Arc<MetadataDbHelper>>>>;
// Original synchronized static TreeMap keeps strong helpers, not a weak cache.
static INSTANCES: Lazy<Helpers> = Lazy::new(|| ReentrantMutex::new(RefCell::new(BTreeMap::new())));
impl MetadataDbHelper {
    fn instance(context: &DictionaryPackContext, client: Option<&[u16]>)
        -> Result<Arc<Self>, DatabaseError> {
        let client = client.unwrap_or(&[]);
        let monitor = INSTANCES.lock();
        let found = monitor.borrow().get(client).cloned();
        if let Some(helper) = found { return Ok(helper); }
        let mut name = units(METADATA_TABLE);
        if !client.is_empty() { name.push('.' as u16); name.extend_from_slice(client); }
        // Original SQLiteOpenHelper(context,name,null,16), lazy path/database.
        // Separate Framework resident source protects the APP schema callback's
        // final release return; an inside-APP source field is not that guard.
        let helper = OpenHelper::new_with_source(&name, 16, WalMode::Default, -1,
            Schema { context: context.clone(), client_id: client.to_vec() },
            Some(context.application.as_reference()))?;
        let helper = Arc::new(Self { helper });
        monitor.borrow_mut().insert(client.to_vec(), helper.clone());
        Ok(helper)
    }
    pub(crate) fn database(context: &DictionaryPackContext, client: Option<&[u16]>)
        -> Result<Database, DatabaseError> {
        Self::instance(context, client)?.helper.writable()
    }
    pub(crate) fn metadata_uri(context: &DictionaryPackContext, client: Option<&[u16]>)
        -> Result<Option<Vec<u16>>, DatabaseError> {
        let database = Self::database(context, None)?;
        let cursor = database.query_cursor(&units(CLIENT_TABLE),
            &[Some(&units("uri"))], Some(&units("clientid = ?")), &[client], None)
            .map_err(cursor_failure)?;
        let result = (|| {
            if !cursor.move_to_first().map_err(cursor_failure)? { return Ok(None); }
            // This tree's MetadataUriGetter.getUri returns baseUri unchanged.
            cursor.string(0).map_err(cursor_failure)
        })();
        // A throwing original finally close supersedes the query/read failure.
        cursor.close().map_err(cursor_failure)?;
        result
    }
    pub(crate) fn is_client_known(context: &DictionaryPackContext, client: Option<&[u16]>)
        -> Result<bool, DatabaseError> {
        Self::metadata_uri(context, client).map(|uri| uri.is_some())
    }
    pub(crate) fn oldest_update_time(context: &DictionaryPackContext)
        -> Result<i64, DatabaseError> {
        let database = Self::database(context, None)?;
        let cursor = database.query_cursor(&units(CLIENT_TABLE),
            &[Some(&units("lastupdate"))], None, &[], None).map_err(cursor_failure)?;
        let result = (|| {
            if !cursor.move_to_first().map_err(cursor_failure)? { return Ok(0); }
            let mut earliest = i64::MAX;
            loop {
                earliest = earliest.min(cursor.long(0).map_err(cursor_failure)?);
                if !cursor.move_to_next().map_err(cursor_failure)? { break; }
            }
            Ok(earliest)
        })();
        cursor.close().map_err(cursor_failure)?;
        result
    }
    pub(crate) fn client_ids(context: &DictionaryPackContext) -> Result<Cursor, DatabaseError> {
        Self::database(context, None)?.query_cursor(&units(CLIENT_TABLE),
            &[Some(&units("clientid"))], None, &[], None).map_err(cursor_failure)
    }
    pub(crate) fn update_client_info(context: &DictionaryPackContext,
        client: Option<&[u16]>, values: &ContentValues) -> Result<(), CallbackFailure> {
        // These reads precede every validity test in the original method. The
        // incoming map is retained, not rebuilt from the recognized columns.
        let values_client = values.get_as_string(Some(&units("clientid")))?;
        let metadata_uri = values.get_as_string(Some(&units("uri")))?;
        let additional_id = values.get_as_string(Some(&units("additionalid")))?;
        if values_client.as_ref().map_or(true, Vec::is_empty)
            || metadata_uri.is_none() || additional_id.is_none() { return Ok(()); }
        let client = client.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if Some(client) != values_client.as_deref() { return Ok(()); }
        values.put_integer(Some(&units("pendingid")), Some(-1))?;
        let database = Self::database(context, Some(&[]))
            .map_err(DatabaseError::into_callback_failure)?;
        // SQLiteDatabase.insert logs/catches its original SQLException and
        // returns -1. Only that real return reaches the update, using the same
        // map (including caller-supplied extra columns and their errors).
        if database.insert_content_values(&units(CLIENT_TABLE), values)
            .map_err(DatabaseError::into_callback_failure)? == -1 {
            database.update_content_values(&units(CLIENT_TABLE), values,
                Some(&units("clientid = ?")), &[Some(client)])
                .map_err(DatabaseError::into_callback_failure)?;
        }
        Ok(())
    }
    pub(crate) fn by_word_list_id(database: &Database, id: Option<&[u16]>, version: i32)
        -> Result<Option<ContentValues>, CallbackFailure> {
        let columns: Vec<_> = METADATA_COLUMNS.iter().map(|column| units(column)).collect();
        let projection: Vec<_> = columns.iter().map(|column| Some(column.as_slice())).collect();
        let version = units(&version.to_string());
        let cursor = database.query_cursor(&units(METADATA_TABLE), &projection,
            Some(&units("id= ? AND version= ? AND formatversion<= ?")),
            &[id, Some(&version), Some(&units("86736212"))], Some(&units("formatversion DESC")))
            .map_err(CursorError::into_callback_failure)?;
        let result = first_line_values(&cursor);
        cursor.close().map_err(CursorError::into_callback_failure)?;
        result
    }
    pub(crate) fn mark_preinstalled(context: &DictionaryPackContext, client: Option<&[u16]>,
        word: &super::word_list_metadata::WordListMetadata) -> Result<(), CallbackFailure> {
        let database = Self::database(context, client).map_err(DatabaseError::into_callback_failure)?;
        if Self::by_word_list_id(&database, Some(&word.id), word.version)?.is_some() {
            let mut message = units("Unexpected state of the word list '");
            message.extend_from_slice(&word.id);
            message.extend(units("'  for a markpreinstalled action. Marking as preinstalled anyway."));
            native_log_output::error_nullable(native_log_output::MAIN,
                Some(&units("DictionaryProvider:MarkPreInstalledAction")), Some(&message))?;
        }
        let values = ContentValues::new()?;
        // Exact makeContentValues mutation order; status/type are supplied by
        // this Action, not copied from the caller's completed object.
        values.put_integer(Some(&units("pendingid")), Some(0))?;
        values.put_integer(Some(&units("type")), Some(2))?;
        values.put_string(Some(&units("id")), Some(&word.id))?;
        values.put_integer(Some(&units("status")), Some(3))?;
        values.put_string(Some(&units("locale")), Some(&word.locale))?;
        values.put_string(Some(&units("description")), Some(&word.description))?;
        values.put_string(Some(&units("filename")), Some(&word.local_filename))?;
        values.put_string(Some(&units("url")), Some(&word.remote_filename))?;
        values.put_long(Some(&units("date")), Some(word.last_update))?;
        values.put_string(Some(&units("rawChecksum")), word.raw_checksum.as_deref())?;
        values.put_integer(Some(&units("remainingRetries")), Some(word.retry_count))?;
        values.put_string(Some(&units("checksum")), Some(&word.checksum))?;
        values.put_long(Some(&units("filesize")), Some(word.file_size))?;
        values.put_integer(Some(&units("version")), Some(word.version))?;
        values.put_integer(Some(&units("formatversion")), Some(word.format_version))?;
        values.put_integer(Some(&units("flags")), Some(0))?;
        database.insert_content_values(&units(METADATA_TABLE), &values)
            .map_err(DatabaseError::into_callback_failure)?;
        Ok(())
    }
    pub(crate) fn installed_deleting_or_available(context: &DictionaryPackContext,
        client: Option<&[u16]>) -> Result<native_database_cursor_client::Cursor, DatabaseError> {
        let columns: Vec<_> = METADATA_COLUMNS.iter().map(|column| units(column)).collect();
        let projection: Vec<_> = columns.iter().map(|column| Some(column.as_slice())).collect();
        // ORDER BY locale belongs in the original query, not in APP sorting of
        // materialized rows; it affects same-category equal-match selection.
        Self::database(context, client)?.query_ordered(&units(METADATA_TABLE), &projection,
            Some(&units("status = ? OR status = ? OR status = ?")),
            &[Some(&units("3")), Some(&units("5")), Some(&units("1"))], Some(&units("locale")))
            .map_err(|error| DatabaseError::from_context(error.into_callback_failure()))
    }
    pub(crate) fn installed_or_deleting_by_id(database: &Database, id: Option<&[u16]>)
        -> Result<Option<ContentValues>, CallbackFailure> {
        let columns: Vec<_> = METADATA_COLUMNS.iter().map(|column| units(column)).collect();
        let projection: Vec<_> = columns.iter().map(|column| Some(column.as_slice())).collect();
        let cursor = database.query_cursor(&units(METADATA_TABLE), &projection,
            Some(&units("id=? AND (status=? OR status=?)")),
            &[id, Some(&units("3")), Some(&units("5"))], None)
            .map_err(CursorError::into_callback_failure)?;
        let result = first_line_values(&cursor);
        cursor.close().map_err(CursorError::into_callback_failure)?;
        result
    }
    pub(crate) fn query_dictionaries(context: &DictionaryPackContext,
        client: Option<&[u16]>) -> Result<native_database_cursor_client::Cursor, DatabaseError> {
        let columns: Vec<_> = ["status", "id", "locale", "description", "date", "filesize", "version"]
            .iter().map(|column| units(column)).collect();
        let projection: Vec<_> = columns.iter().map(|column| Some(column.as_slice())).collect();
        // This is the original public whole-list query. SQL itself filters empty
        // locales and orders by locale; no row sorting/filtering inside the APP.
        Self::database(context, client)?.query_ordered(&units(METADATA_TABLE), &projection,
            Some(&units("locale != ?")), &[Some(&[])], Some(&units("locale")))
            .map_err(|error| DatabaseError::from_context(error.into_callback_failure()))
    }
    pub(crate) fn delete_client(context: &DictionaryPackContext, client: Option<&[u16]>)
        -> Result<bool, DatabaseError> {
        let database = Self::database(context, client)?;
        sql(&database, "DROP TABLE IF EXISTS pendingUpdates")?;
        sql(&database, METADATA_CREATE)?;
        // The per-client table commits before removing its primary-db entry;
        // failure here does not recreate the deleted metadata.
        Self::database(context, Some(&[]))?.delete(&units(CLIENT_TABLE),
            Some(&units("clientid = ?")), &[client]).map(|rows| rows != 0)
    }
}

fn cursor_failure(error: CursorError) -> DatabaseError {
    DatabaseError::from_context(error.into_callback_failure())
}

fn first_line_values(cursor: &Cursor) -> Result<Option<ContentValues>, CallbackFailure> {
    if !cursor.move_to_first().map_err(CursorError::into_callback_failure)? { return Ok(None); }
    let result = ContentValues::new()?;
    for (column, integer) in [("pendingid", true), ("type", true), ("status", true),
        ("id", false), ("locale", false), ("description", false), ("filename", false),
        ("url", false), ("date", true), ("rawChecksum", false), ("checksum", false),
        ("remainingRetries", true), ("filesize", true), ("version", true),
        ("formatversion", true), ("flags", true)] {
        let key = units(column);
        let index = cursor.column_index(&key).map_err(CursorError::into_callback_failure)?;
        if integer {
            result.put_integer(Some(&key),
                Some(cursor.int(index).map_err(CursorError::into_callback_failure)?))?;
        } else {
            result.put_string(Some(&key),
                cursor.string(index).map_err(CursorError::into_callback_failure)?.as_deref())?;
        }
    }
    if cursor.move_to_next().map_err(CursorError::into_callback_failure)? {
        native_log_output::error_nullable(native_log_output::MAIN, Some(&units(TAG)),
            Some(&units("Several SQL results when we expected only one!")))?;
    }
    Ok(Some(result))
}
