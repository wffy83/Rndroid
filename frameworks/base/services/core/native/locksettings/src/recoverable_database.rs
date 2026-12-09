// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RecoverableKeyStoreDbHelper and getUserSerialNumbers, at their original service owner.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_sqlite_runtime_client::{BindValue, Database, DatabaseError, OpenHelper, OpenHelperCallbacks, WalMode};
use std::{collections::{BTreeMap, HashMap, hash_map::DefaultHasher}, hash::BuildHasherDefault, sync::Arc};

/// Original WrappedKey's database values. SQL NULL survives even in fields not annotated nullable.
pub struct WrappedKey {
    /// Wrapping nonce bytes, not an initialized cipher/key provider.
    pub nonce: Option<Vec<u8>>,
    /// Encrypted key material.
    pub key_material: Option<Vec<u8>>,
    /// Optional authenticated metadata.
    pub key_metadata: Option<Vec<u8>>,
    /// Generation supplied by the original filtered query.
    pub platform_key_generation_id: i32,
    /// Stored recovery status, narrowed by the original cursor conversion.
    pub recovery_status: i32,
}
/// Original HashMap value contract: nullable String keys, replacement, no promised iteration order.
/// The language container does not introduce a random-source operation at construction.
pub type WrappedKeys = HashMap<Option<Vec<u16>>, WrappedKey, BuildHasherDefault<DefaultHasher>>;

/// The original Context edge, supplied by the service construction path, not a fixed /data path.
pub trait DatabaseContext: Send + Sync + 'static {
    /// Delegates to the actual Context.getDatabasePath, preserving directory effects and errors.
    fn database_path(&self, name: &[u16]) -> Result<Vec<u16>, DatabaseError>;
}
struct RecoverableKeyStoreDbHelper(Arc<dyn DatabaseContext>);
const KEYS: &str = "CREATE TABLE keys( _id INTEGER PRIMARY KEY,user_id INTEGER,uid INTEGER,alias TEXT,nonce BLOB,wrapped_key BLOB,platform_key_generation_id INTEGER,last_synced_at INTEGER,recovery_status INTEGER,key_metadata BLOB,UNIQUE(uid,alias))";
const USERS: &str = "CREATE TABLE user_metadata( _id INTEGER PRIMARY KEY,user_id INTEGER UNIQUE,platform_key_generation_id INTEGER,user_serial_number INTEGER DEFAULT -1,bad_remote_guess_counter INTEGER DEFAULT 0)";
const RECOVERY: &str = "CREATE TABLE recovery_service_metadata (_id INTEGER PRIMARY KEY,user_id INTEGER,uid INTEGER,snapshot_version INTEGER,should_create_snapshot INTEGER,active_root_of_trust TEXT,public_key BLOB,cert_path BLOB,cert_serial INTEGER,secret_types TEXT,counter_id INTEGER,server_params BLOB,UNIQUE(user_id,uid))";
const ROOT: &str = "CREATE TABLE root_of_trust (_id INTEGER PRIMARY KEY,user_id INTEGER,uid INTEGER,root_alias TEXT,cert_path BLOB,cert_serial INTEGER,UNIQUE(user_id,uid,root_alias))";
const TAG: &str = "RecoverableKeyStoreDbHp";
fn exec(database: &Database, sql: &str) -> Result<(), DatabaseError> {
    database.execute_schema(&sql.to_utf16_vec())
}
fn add(database: &Database, table: &str, column: &str, kind: &str) -> Result<(), DatabaseError> {
    log::debug!(target: TAG, "Adding column {} to {}.", column, table);
    exec(database, &format!("ALTER TABLE {} ADD COLUMN {} {};", table, column, kind))
}
fn drop_tables(database: &Database) -> Result<(), DatabaseError> {
    for table in ["keys", "user_metadata", "recovery_service_metadata", "root_of_trust"] {
        exec(database, &format!("DROP TABLE IF EXISTS {}", table))?;
    }
    Ok(())
}
impl OpenHelperCallbacks for RecoverableKeyStoreDbHelper {
    fn database_path(&self, name: &[u16]) -> Result<Vec<u16>, DatabaseError> { self.0.database_path(name) }
    fn on_create(&self, database: &Database) -> Result<(), DatabaseError> {
        for sql in [KEYS, USERS, RECOVERY, ROOT] { exec(database, sql)?; }
        Ok(())
    }
    fn on_downgrade(&self, database: &Database, _old: i32, _new: i32) -> Result<(), DatabaseError> {
        log::error!(target: TAG, "Recreating recoverablekeystore after unexpected version downgrade.");
        drop_tables(database)?;
        self.on_create(database)
    }
    fn on_upgrade(&self, database: &Database, mut old: i32, new: i32) -> Result<(), DatabaseError> {
        let result: Result<bool, DatabaseError> = (|| {
            if old < 2 {
                drop_tables(database)?;
                self.on_create(database)?;
                return Ok(true);
            }
            if old < 3 && new >= 3 {
                add(database, "recovery_service_metadata", "cert_path", "BLOB")?;
                add(database, "recovery_service_metadata", "cert_serial", "INTEGER")?;
                old = 3;
            }
            if old < 4 && new >= 4 {
                log::debug!(target: TAG, "Updating recoverable keystore database to version 4");
                exec(database, ROOT)?;
                add(database, "recovery_service_metadata", "active_root_of_trust", "TEXT")?;
                old = 4;
            }
            if old < 5 && new >= 5 {
                log::debug!(target: TAG, "Updating recoverable keystore database to version 5");
                add(database, "keys", "key_metadata", "BLOB")?;
                old = 5;
            }
            if old < 6 && new >= 6 {
                log::debug!(target: TAG, "Updating recoverable keystore database to version 6");
                add(database, "user_metadata", "user_serial_number", "INTEGER DEFAULT -1")?;
                old = 6;
            }
            if old < 7 && new >= 7 {
                log::debug!(target: TAG, "Updating recoverable keystore database to version 7");
                match add(database, "user_metadata", "bad_remote_guess_counter", "INTEGER DEFAULT 0") {
                    Err(e) if e.is_sqlite() => log::warn!(target: TAG,
                        "Column was added without version update - ignore error: {}", e),
                    other => other?,
                }
                old = 7;
            }
            Ok(false)
        })();
        match result {
            Err(e) if e.is_sqlite() => {
                log::error!(target: TAG, "Recreating recoverablekeystore after unexpected upgrade error. {}", e);
                drop_tables(database)?;
                self.on_create(database)
            }
            Err(e) => Err(e),
            Ok(recreated) => {
                if !recreated && old != new {
                    log::error!(target: TAG, "Failed to update recoverablekeystore database to the most recent version");
                }
                Ok(())
            }
        }
    }
}
/// Original RecoverableKeyStoreDb database identity, independent of LockSettingsStorage's helper.
pub struct RecoverableKeyStoreDb { helper: OpenHelper }
impl RecoverableKeyStoreDb {
    /// Original getAllKeys query and decoding, including all three selection constraints.
    /// This loads wrapped bytes only; it does not initialize crypto or a Java provider chain.
    pub fn all_keys(&self, user_id: i32, recovery_agent_uid: i32,
        platform_key_generation_id: i32) -> Result<WrappedKeys, DatabaseError> {
        let database = self.helper.readable()?;
        let columns: Vec<Vec<u16>> = ["_id", "nonce", "wrapped_key", "alias", "recovery_status",
            "key_metadata"].iter().map(|value| value.to_utf16_vec()).collect();
        let projection: Vec<&[u16]> = columns.iter().map(Vec::as_slice).collect();
        let selection: Vec<u16> = "user_id = ? AND uid = ? AND platform_key_generation_id = ?"
            .to_utf16_vec();
        let args: Vec<Vec<u16>> = [user_id, recovery_agent_uid, platform_key_generation_id]
            .iter().map(|value| value.to_string().to_utf16_vec()).collect();
        let args: Vec<&[u16]> = args.iter().map(Vec::as_slice).collect();
        let mut cursor = database.query(&"keys".to_utf16_vec(), &projection,
            Some(&selection), &args)?;
        let mut keys = WrappedKeys::default();
        while cursor.move_next()? {
            let index = cursor.column_index(&columns[1])?;
            let nonce = cursor.blob(index)?;
            let index = cursor.column_index(&columns[2])?;
            let key_material = cursor.blob(index)?;
            let index = cursor.column_index(&columns[3])?;
            let alias = cursor.string(index)?;
            let index = cursor.column_index(&columns[4])?;
            let recovery_status = cursor.int(index)?;
            let index = cursor.column_index(&columns[5])?;
            let key_metadata = if cursor.is_null(index)? { None } else { cursor.blob(index)? };
            keys.insert(alias, WrappedKey { nonce, key_material, key_metadata,
                platform_key_generation_id, recovery_status });
        }
        Ok(keys)
    }
    /// newInstance: explicit WAL, then the original idle timeout 30 (milliseconds, despite its name).
    pub fn new(context: Arc<dyn DatabaseContext>) -> Result<Self, DatabaseError> {
        Ok(Self { helper: OpenHelper::new(&"recoverablekeystore.db".to_utf16_vec(),
            7, WalMode::Enabled, 30, RecoverableKeyStoreDbHelper(context))? })
    }
    /// Real user_metadata query consumed by CleanupManager.verifyKnownUsers, including empty results.
    /// Integer hash order in the original ArrayMap is ascending user id; duplicate ids replace.
    pub fn user_serial_numbers(&self) -> Result<BTreeMap<i32, i64>, DatabaseError> {
        let database = self.helper.readable()?;
        let user: Vec<u16> = "user_id".to_utf16_vec();
        let serial: Vec<u16> = "user_serial_number".to_utf16_vec();
        let mut cursor = database.query(&"user_metadata".to_utf16_vec(),
            &[&user, &serial], None, &[])?;
        let mut numbers = BTreeMap::new();
        while cursor.move_next()? {
            let index = cursor.column_index(&user)?;
            let user = cursor.int(index)?;
            let index = cursor.column_index(&serial)?;
            let serial = cursor.long(index)?;
            numbers.insert(user, serial);
        }
        Ok(numbers)
    }
    /// Original setUserSerialNumber: ensure metadata with IGNORE, then update only the two fields.
    /// The two helper calls and writes are separate, as in AOSP; no new transaction/REPLACE.
    pub fn set_user_serial_number(&self, user_id: i32, serial_number: i64) -> Result<i64, DatabaseError> {
        let database = self.helper.writable()?;
        let table: Vec<u16> = "user_metadata".to_utf16_vec();
        let user: Vec<u16> = "user_id".to_utf16_vec();
        let serial: Vec<u16> = "user_serial_number".to_utf16_vec();
        let selection: Vec<u16> = "user_id = ?".to_utf16_vec();
        let argument: Vec<u16> = user_id.to_string().to_utf16_vec();
        let ensured = self.helper.writable()?;
        ensured.insert_ignore(&table, &[(&user, BindValue::Integer(i64::from(user_id)))])?;
        database.update(&table, &[(&user, BindValue::Integer(i64::from(user_id))),
            (&serial, BindValue::Integer(serial_number))], Some(&selection), &[Some(&argument)])
            .map(i64::from)
    }
    /// Original recovery-agent query: preserves cursor order, duplicates and integer conversion.
    pub fn recovery_agents(&self, user_id: i32) -> Result<Vec<i32>, DatabaseError> {
        let database = self.helper.readable()?;
        let uid: Vec<u16> = "uid".to_utf16_vec();
        let table: Vec<u16> = "recovery_service_metadata".to_utf16_vec();
        let selection: Vec<u16> = "user_id = ?".to_utf16_vec();
        let argument: Vec<u16> = user_id.to_string().to_utf16_vec();
        let mut cursor = database.query(&table, &[&uid], Some(&selection), &[&argument])?;
        let mut agents = Vec::with_capacity(cursor.count()? as usize);
        while cursor.move_next()? {
            let column = cursor.column_index(&uid)?;
            agents.push(cursor.int(column)?);
        }
        Ok(agents)
    }
    /// Missing metadata yields -1; a present SQL NULL follows Cursor.getInt and yields 0.
    pub fn platform_key_generation_id(&self, user_id: i32) -> Result<i32, DatabaseError> {
        let database = self.helper.readable()?;
        let column: Vec<u16> = "platform_key_generation_id".to_utf16_vec();
        let table: Vec<u16> = "user_metadata".to_utf16_vec();
        let selection: Vec<u16> = "user_id = ?".to_utf16_vec();
        let argument: Vec<u16> = user_id.to_string().to_utf16_vec();
        let mut cursor = database.query(&table, &[&column], Some(&selection), &[&argument])?;
        if cursor.count()? == 0 { return Ok(-1); }
        cursor.move_to(0)?;
        let column = cursor.column_index(&column)?;
        cursor.int(column)
    }
    /// Original removeUserFromAllTables: four independent helper/write calls in owner order.
    /// A failure stops later deletes; no new transaction or all-users deletion is introduced.
    pub fn remove_user_from_all_tables(&self, user_id: i32) -> Result<(), DatabaseError> {
        for table in ["keys", "user_metadata", "recovery_service_metadata", "root_of_trust"] {
            let database = self.helper.writable()?;
            let selection: Vec<u16> = "user_id = ?".to_utf16_vec();
            let argument: Vec<u16> = user_id.to_string().to_utf16_vec();
            let _deleted = database.delete(&table.to_utf16_vec(),
                Some(&selection), &[Some(&argument)])? > 0;
        }
        Ok(())
    }
    /// Releases the same OpenHelper/database; cursors are scoped to each query.
    pub fn close(&self) -> Result<(), DatabaseError> { self.helper.close() }
}
