// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LockSettingsStorage's database/cache path, separate from RecoverableKeyStoreDb.
//! File/SP/escrow/FRP storage is not exposed by this database-only implementation.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_context_impl::NativeApplicationContext;
use native_monitor_client::Monitor;
use native_framework::native_sqlite_runtime_client::{Database, DatabaseError, InsertValue, OpenHelper,
    OpenHelperCallbacks, WalMode};
use std::{cell::RefCell, collections::HashMap, fs, io::{self, Write}, path::PathBuf,
    sync::{Arc, Mutex}};

fn units(value: &str) -> Vec<u16> { value.to_utf16_vec() }
const USER_FRP: i32 = -9999; // LockPatternUtils: UserHandle.USER_NULL + 1.
#[derive(Clone)]
enum CachedValue { Missing, Value(Option<Vec<u16>>), File(Option<Vec<u8>>), Fetched }
#[derive(Eq, PartialEq, Hash)]
enum CacheKey { Value(i32, Option<Vec<u16>>), File(PathBuf), Fetched(i32) }
#[derive(Default)]
struct CacheState { entries: HashMap<CacheKey, CachedValue>, version: i32 }
// One original Cache monitor/version for key-value and fetched entries. Future file consumers
// must extend this same cache, not invent an independent version domain for file writes.
pub(in crate::locksettings_storage) struct StorageCache { monitor: Monitor, state: RefCell<CacheState> }
unsafe impl Sync for StorageCache {} // All access is under the original recursive monitor.
impl StorageCache {
    fn new() -> Self { Self { monitor: Monitor::new(), state: RefCell::new(CacheState::default()) } }
    fn read(&self, key: &CacheKey) -> (Option<CachedValue>, i32) {
        let _guard = self.monitor.enter();
        let state = self.state.borrow();
        (state.entries.get(key).cloned(), state.version)
    }
    fn put(&self, key: CacheKey, value: CachedValue) {
        let _guard = self.monitor.enter();
        let mut state = self.state.borrow_mut();
        state.entries.insert(key, value);
        state.version = state.version.wrapping_add(1);
    }
    fn put_if_unchanged(&self, key: CacheKey, value: CachedValue, version: i32) {
        let _guard = self.monitor.enter();
        let mut state = self.state.borrow_mut();
        if state.version == version { state.entries.entry(key).or_insert(value); }
        // Original cache-fill reads do not advance mVersion, including a whole prefetch batch.
    }
    fn remove(&self, key: &CacheKey) {
        let _guard = self.monitor.enter();
        let mut state = self.state.borrow_mut();
        state.entries.remove(key);
        state.version = state.version.wrapping_add(1); // Even when absent.
    }
    fn start_prefetch(&self, user: i32) -> Option<i32> {
        let _guard = self.monitor.enter();
        let mut state = self.state.borrow_mut();
        if state.entries.contains_key(&CacheKey::Fetched(user)) { return None; }
        state.entries.insert(CacheKey::Fetched(user), CachedValue::Fetched);
        state.version = state.version.wrapping_add(1);
        Some(state.version)
    }
}
type OnCreate = Arc<dyn Fn(&Database) -> Result<(), DatabaseError> + Send + Sync>;
// Rust synchronization only publishes the original nullable callback reference. The callback
// executes outside this lock, under the original OpenHelper monitor; no cache borrow spans SQL.
type CallbackSlot = Arc<Mutex<Option<OnCreate>>>;
struct DatabaseHelper { context: NativeApplicationContext, callback: CallbackSlot }
impl OpenHelperCallbacks for DatabaseHelper {
    fn database_path(&self, name: &[u16]) -> Result<Vec<u16>, DatabaseError> {
        self.context.get_database_path_utf16(name).map(|file| file.as_utf16().to_vec())
            .map_err(DatabaseError::from_context)
    }
    fn on_create(&self, database: &Database) -> Result<(), DatabaseError> {
        database.execute_schema(&units("CREATE TABLE locksettings (_id INTEGER PRIMARY KEY AUTOINCREMENT,name TEXT,user INTEGER,value TEXT);"))?;
        let callback = self.callback.lock().unwrap().clone();
        if let Some(callback) = callback { callback(database)?; }
        Ok(())
    }
    fn on_upgrade(&self, _database: &Database, old: i32, _new: i32) -> Result<(), DatabaseError> {
        // Version 1's former widget migration is now defunct. No table recreation or deletion.
        let version = if old == 1 { 2 } else { old };
        if version != 2 {
            native_framework::native_log_println::println_buffer(3, 5, &units("LockSettingsDB"), &units("Failed to upgrade database!"));
        }
        Ok(())
    }
    // Downgrade inherits the real SQLiteOpenHelper SQLiteException; never deletes this DB.
}

/// One original LockSettingsStorage identity: independent helper plus its own versioned cache.
pub struct LockSettingsStorage {
    helper: OpenHelper,
    pub(in crate::locksettings_storage) cache: Arc<StorageCache>,
    callback: CallbackSlot,
    file_write_lock: Monitor,
}
impl LockSettingsStorage {
    /// Construction is lazy: no database/property read until an actual open requires onCreate.
    pub fn new(context: NativeApplicationContext) -> Result<Self, DatabaseError> {
        let cache = Arc::new(StorageCache::new());
        let callback = Arc::new(Mutex::new(None));
        let helper = OpenHelper::new(&units("locksettings.db"), 2, WalMode::Disabled, 30_000,
            DatabaseHelper { context, callback: callback.clone() })?;
        Ok(Self { helper, cache, callback, file_write_lock: Monitor::new() })
    }
    pub(in crate::locksettings_storage) fn set_database_on_create_callback(&self, callback: OnCreate) {
        let previous = self.callback.lock().unwrap().replace(callback);
        drop(previous); // Never release captures while holding the reference-publication lock.
    }
    /// Original package-local writeKeyValue; no BackupManager/FRP policy is bypassed through a
    /// falsely implemented public setString. Those service/setter consumers are still separate.
    pub fn write_key_value(&self, key: Option<&[u16]>, value: Option<&[u16]>, user: i32)
        -> Result<(), DatabaseError> {
        Self::write_key_value_in(&self.helper.writable()?, &self.cache, key, value, user)
    }
    pub(in crate::locksettings_storage) fn write_key_value_in(database: &Database, cache: &StorageCache,
        key: Option<&[u16]>, value: Option<&[u16]>, user: i32) -> Result<(), DatabaseError> {
        let table = units("locksettings");
        let selection = units("name=? AND user=?");
        let user_argument = units(&user.to_string());
        let name = units("name");
        let user_column = units("user");
        let value_column = units("value");
        database.begin_transaction()?;
        let result = (|| {
            database.delete(&table, Some(&selection), &[key, Some(&user_argument)])?;
            // insert() catches SQL errors and may return -1. Original code ignores that row id,
            // marks success, then updates the cache before endTransaction; do not add rollback.
            database.insert_text_integer(&table, &[
                (&name, key.map_or(InsertValue::Null, InsertValue::Text)),
                (&user_column, InsertValue::Integer(i64::from(user))),
                (&value_column, value.map_or(InsertValue::Null, InsertValue::Text)),
            ])?;
            database.set_transaction_successful()?;
            cache.put(CacheKey::Value(user, key.map(<[u16]>::to_vec)),
                CachedValue::Value(value.map(<[u16]>::to_vec)));
            Ok(())
        })();
        // Java finally: endTransaction failure replaces a prior error, not vice versa.
        database.end_transaction()?;
        result
    }
    /// DEFAULT sentinel, SQL NULL and empty String stay distinct, including cached reads.
    pub fn read_key_value(&self, key: Option<&[u16]>, default: Option<&[u16]>, user: i32)
        -> Result<Option<Vec<u16>>, DatabaseError> {
        let cache_key = CacheKey::Value(user, key.map(<[u16]>::to_vec));
        let (cached, version) = self.cache.read(&cache_key);
        let value = if let Some(cached) = cached { cached } else {
            let database = self.helper.readable()?;
            let mut cursor = database.query_with_nullable_arguments(&units("locksettings"),
                &[&units("value")], Some(&units("user=? AND name=?")),
                &[Some(&units(&user.to_string())), key])?;
            let value = if cursor.move_to(0)? { CachedValue::Value(cursor.string(0)?) }
                else { CachedValue::Missing };
            cursor.close();
            self.cache.put_if_unchanged(cache_key, value.clone(), version);
            value
        };
        match value {
            CachedValue::Missing => Ok(default.map(<[u16]>::to_vec)),
            CachedValue::Value(value) => Ok(value),
            CachedValue::File(_) | CachedValue::Fetched => unreachable!("key-value cache type"),
        }
    }

    /// Original readSyntheticPasswordState uses the same LockSettingsStorage mCache/version as
    /// key-value reads. FileNotFound and IOException both cache null and return null; they do not
    /// synthesize an empty key blob or bypass the original path under data/system_de.
    pub fn read_synthetic_password_state(&self, user_id: i32, protector_id: i64,
        name: &str) -> Result<Option<Vec<u8>>, native_framework::native_environment_root::Failure> {
        let path = Self::synthetic_password_directory(user_id)?
            .join(Self::protector_file_name(protector_id, name));
        let key = CacheKey::File(path.clone());
        let (cached, version) = self.cache.read(&key);
        if let Some(CachedValue::File(value)) = cached { return Ok(value); }
        let value = match std::fs::read(&path) {
            Ok(value) => Some(value),
            Err(error) => {
                if error.kind() != std::io::ErrorKind::NotFound {
                    native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "LockSettingsStorage",
                        &format!("Cannot read file {error}"));
                }
                None
            }
        };
        self.cache.put_if_unchanged(key, CachedValue::File(value.clone()), version);
        Ok(value)
    }

    fn synthetic_password_directory(user_id: i32)
        -> Result<PathBuf, native_framework::native_environment_root::Failure> {
        Ok(native_framework::native_environment_root::data_platform_path()?
            .join("system_de").join(user_id.to_string()).join("spblob"))
    }

    fn protector_file_name(protector_id: i64, name: &str) -> String {
        format!("{:016x}.{name}", protector_id as u64)
    }

    /// An I/O error cannot free an allocated slot or select another protector type.
    pub(in crate::locksettings_storage) fn read_weaver_slot_record(&self, user: i32, protector: i64)
        -> Result<Option<Vec<u8>>, native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_handler_runtime::CallbackFailure;
        let directory = Self::synthetic_password_directory(user).map_err(CallbackFailure::new)?;
        let path = directory.join(Self::protector_file_name(protector, "weaver"));
        match fs::read(path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub(in crate::locksettings_storage) fn weaver_slot_records(&self, user: i32)
        -> Result<Vec<Vec<u8>>, native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_handler_runtime::CallbackFailure;
        let directory = Self::synthetic_password_directory(user).map_err(CallbackFailure::new)?;
        let entries = match fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(CallbackFailure::new(error)),
        };
        let mut records = Vec::new();
        for entry in entries {
            let path = entry.map_err(CallbackFailure::new)?.path();
            if path.extension().is_some_and(|suffix| suffix == "weaver") {
                records.push(fs::read(path).map_err(CallbackFailure::new)?);
            }
        }
        Ok(records)
    }

    /// Writes the original AtomicFile under mFileWriteLock. The caller syncs
    /// the directory after creating all of a protector's files.
    pub(in crate::locksettings_storage) fn write_synthetic_password_state(&self, user: i32, protector: i64,
        name: &str, bytes: &[u8]) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_handler_runtime::CallbackFailure;
        let directory = Self::synthetic_password_directory(user).map_err(CallbackFailure::new)?;
        let _guard = self.file_write_lock.enter();
        match fs::create_dir(&directory) {
            Ok(()) => (),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
            Err(error) => return Err(CallbackFailure::new(error)),
        }
        let path = directory.join(Self::protector_file_name(protector, name));
        let mut file = native_framework::native_atomic_file::AtomicFile::from_native_path(&path)
            .map_err(CallbackFailure::new)?;
        let mut output = file.start_write(0).map_err(CallbackFailure::new)?;
        if let Err(error) = output.write_all(bytes).and_then(|()| output.sync_all()) {
            file.fail_write(Some(&output)).map_err(CallbackFailure::new)?;
            return Err(CallbackFailure::new(error));
        }
        file.finish_write(Some(&output)).map_err(CallbackFailure::new)?;
        // AtomicFile.finishWrite logs a failed rename. A protector's ID must
        // only be published after the committed bytes are readable.
        let committed = crate::locksettings_storage::synthetic_password_crypto::Secret::new(
            fs::read(&path).map_err(CallbackFailure::new)?);
        if committed.bytes() != bytes {
            return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::InvalidData,
                "Synthetic password state did not commit")));
        }
        self.cache.put(CacheKey::File(path), CachedValue::File(Some(bytes.to_vec())));
        Ok(())
    }

    pub(in crate::locksettings_storage) fn sync_synthetic_password_state(&self, user: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_handler_runtime::CallbackFailure;
        let directory = Self::synthetic_password_directory(user).map_err(CallbackFailure::new)?;
        fs::File::open(directory).and_then(|file| file.sync_all()).map_err(CallbackFailure::new)
    }

    /// Java listSyntheticPasswordProtectorsForUser; visits the entries in the
    /// original directory and only admits the requested state file suffix.
    pub(in crate::locksettings_storage) fn list_synthetic_password_protectors(&self, user: i32, state_name: &str)
        -> Result<Vec<i64>, native_framework::native_environment_root::Failure> {
        let directory = Self::synthetic_password_directory(user)?;
        let Ok(entries) = fs::read_dir(&directory) else { return Ok(Vec::new()); };
        let mut protectors = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some((id, suffix)) = name.to_str().and_then(|name| name.split_once('.')) else {
                continue;
            };
            if suffix != state_name { continue; }
            match u64::from_str_radix(id, 16) {
                Ok(id) => protectors.push(id as i64),
                Err(_) => {
                    native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                        "LockSettingsStorage", &format!("Failed to parse protector ID {id}"));
                }
            }
        }
        Ok(protectors)
    }

    /// Original best-effort zeroization, including deletion of AtomicFile siblings.
    pub(in crate::locksettings_storage) fn delete_synthetic_password_state(&self, user: i32, protector: i64, name: &str)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_handler_runtime::CallbackFailure;
        let directory = Self::synthetic_password_directory(user).map_err(CallbackFailure::new)?;
        let path = directory.join(Self::protector_file_name(protector, name));
        let _guard = self.file_write_lock.enter();
        if path.exists() {
            let zeroize = (|| -> io::Result<()> {
                let mut output = fs::OpenOptions::new().write(true).open(&path)?;
                let mut remaining = output.metadata()?.len();
                let zeros = [0; 4096];
                while remaining != 0 {
                    let count = remaining.min(zeros.len() as u64) as usize;
                    output.write_all(&zeros[..count])?;
                    remaining -= count as u64;
                }
                output.sync_all()
            })();
            if let Err(error) = zeroize {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                    "LockSettingsStorage", &format!("Failed to zeroize {}: {error}", path.display()));
            }
        }
        let file = native_framework::native_atomic_file::AtomicFile::from_native_path(&path)
            .map_err(CallbackFailure::new)?;
        file.delete().map_err(CallbackFailure::new)?;
        self.cache.put(CacheKey::File(path), CachedValue::File(None));
        Ok(())
    }
    /// Original getString: FRP returns null before any database access, regardless of default.
    pub fn get_string(&self, key: Option<&[u16]>, default: Option<&[u16]>, user: i32)
        -> Result<Option<Vec<u16>>, DatabaseError> {
        if user == USER_FRP { Ok(None) } else { self.read_key_value(key, default, user) }
    }
    /// Empty/null use caller default; only exactly "1" and lowercase "true" are true.
    pub fn get_boolean(&self, key: Option<&[u16]>, default: bool, user: i32)
        -> Result<bool, DatabaseError> {
        let value = self.get_string(key, None, user)?;
        Ok(match value.as_deref() {
            None | Some([]) => default,
            Some(value) => value == [49] || value == [116, 114, 117, 101],
        })
    }
    /// Original removeKey invalidates even an absent entry, before transaction completion.
    pub fn remove_key(&self, key: Option<&[u16]>, user: i32) -> Result<(), DatabaseError> {
        let database = self.helper.writable()?;
        database.begin_transaction()?;
        let result = (|| {
            database.delete(&units("locksettings"), Some(&units("name=? AND user=?")),
                &[key, Some(&units(&user.to_string()))])?;
            database.set_transaction_successful()?;
            self.cache.remove(&CacheKey::Value(user, key.map(<[u16]>::to_vec)));
            Ok(())
        })();
        database.end_transaction()?;
        result
    }
    /// Original prefetch sets its marker before opening; failures do not clear that marker.
    /// Read-side cache fills must never overwrite a concurrent writer/remover's newer version.
    pub fn prefetch_user(&self, user: i32) -> Result<(), DatabaseError> {
        let version = match self.cache.start_prefetch(user) { Some(v) => v, None => return Ok(()) };
        let database = self.helper.readable()?;
        let mut cursor = database.query(&units("locksettings"), &[&units("name"), &units("value")],
            Some(&units("user=?")), &[&units(&user.to_string())])?;
        while cursor.move_next()? {
            let key = cursor.string(0)?;
            let value = cursor.string(1)?;
            self.cache.put_if_unchanged(CacheKey::Value(user, key), CachedValue::Value(value), version);
        }
        cursor.close();
        Ok(())
    }
    /// Original database closure does not clear the storage's separately owned cache.
    pub fn close_database(&self) -> Result<(), DatabaseError> { self.helper.close() }
    /// Original cache-only invalidation, including the version increment even if already empty.
    pub fn clear_cache(&self) {
        let _guard = self.cache.monitor.enter();
        let mut state = self.cache.state.borrow_mut();
        state.entries.clear();
        state.version = state.version.wrapping_add(1);
    }
}
