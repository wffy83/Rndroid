// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SQLiteDatabase constructor / SQLiteConnection opening using the shared Framework globals.
//! The C++ connection owns the handle. Java policy is translated here, not in its Settings caller.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::error::Error;
use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::Mutex;
use super::statements::{Failure as StatementFailure, Value};
use native_block_guard_abi as guard;
#[cfg(native_framework_libcore)]
use crate::native_block_guard::thread_operation;
#[cfg(not(native_framework_libcore))]
use native_block_guard_abi::thread_operation;
type Failure = unsafe extern "C" fn(*mut c_void, i32, *const c_char, *const c_char);
extern "C" {
    fn native_sqlite_connection_open(path: *const c_char, flags: i32, label: *const c_char,
        trace: bool, profile: bool, size: i32, count: i32, context: *mut c_void, failure: Failure) -> *mut c_void;
    fn native_sqlite_connection_handle(connection: *mut c_void) -> *mut rusqlite::ffi::sqlite3;
    fn native_sqlite_connection_is_memory(connection: *mut c_void) -> bool;
    fn native_sqlite_connection_close(connection: *mut c_void, context: *mut c_void, failure: Failure) -> i32;
    fn register_localized_collators(db: *mut rusqlite::ffi::sqlite3, locale: *const c_char, utf16: i32) -> i32;
    fn __android_log_is_loggable(priority: i32, tag: *const c_char, default: i32) -> i32;
}

static TRACE: Mutex<Option<(bool, bool)>> = Mutex::new(None);
fn debug_flags() -> (bool, bool) {
    *TRACE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get_or_insert_with(|| unsafe {
        (__android_log_is_loggable(2, b"SQLiteStatements\0".as_ptr().cast(), 4) != 0,
         __android_log_is_loggable(2, b"SQLiteTime\0".as_ptr().cast(), 4) != 0)
    })
}
// Original GetStringUTFChars carrier, preserving UTF-16 units (including NUL) for the C++ entry.
pub(super) fn modified_utf8(units: &[u16]) -> CString {
    let mut bytes = Vec::new();
    for &unit in units {
        if unit != 0 && unit < 128 { bytes.push(unit as u8); }
        else if unit < 2048 { bytes.extend([0xc0 | (unit >> 6) as u8, 0x80 | (unit & 63) as u8]); }
        else { bytes.extend([0xe0 | (unit >> 12) as u8, 0x80 | ((unit >> 6) & 63) as u8, 0x80 | (unit & 63) as u8]); }
    }
    CString::new(bytes).expect("modified UTF-8 contains no zero byte")
}
unsafe extern "C" fn failure(raw: *mut c_void, code: i32, message: *const c_char, detail: *const c_char) {
    *raw.cast::<String>() = format!("{} (code {}): {}", CStr::from_ptr(message).to_string_lossy(),
        code, CStr::from_ptr(detail).to_string_lossy());
}
unsafe extern "C" fn open_failure(raw: *mut c_void, code: i32, message: *const c_char, detail: *const c_char) {
    *raw.cast::<Option<Error>>() = Some(Error::Sqlite { code,
        message: format!("{} (code {}): {}", CStr::from_ptr(message).to_string_lossy(),
            code, CStr::from_ptr(detail).to_string_lossy()) });
}
pub(super) struct NativeConnection(std::cell::Cell<*mut c_void>, super::statements::Cache);
// A pool transfers exclusive use between threads, just as the original SQLiteConnectionPool.
// No two leases may use this SQLITE_OPEN_NOMUTEX connection concurrently.
// Cached Rc statement references are owner-private; none escapes a synchronous execution.
unsafe impl Send for NativeConnection {}
impl NativeConnection {
    pub(super) fn inserted_id(&self, sql: &[u16], args: &[Value<'_>], only_readonly: bool) -> Result<i64, Error> {
        self.1.inserted_id(self.handle().cast(), sql, args, only_readonly, |readonly| self.policy(readonly))
    }
    pub(super) fn execute(&self, sql: &[u16], args: &[Value<'_>], only_readonly: bool) -> Result<(), Error> {
        self.1.execute(self.handle().cast(), sql, args, only_readonly, |readonly| self.policy(readonly))
    }
    pub(super) fn changed_rows(&self, sql: &[u16], args: &[Value<'_>], only_readonly: bool) -> Result<i32, Error> {
        self.1.changed_rows(self.handle().cast(), sql, args, only_readonly, |readonly| self.policy(readonly))
    }
    pub(super) fn prepare(&self, sql: &[u16]) -> Result<super::statements::StatementInfo, Error> {
        self.1.prepare(self.handle().cast(), sql)
    }
    pub(super) fn fill_window(&self, sql: &[u16], args: &[Value<'_>], only_readonly: bool,
        fill: super::window::Fill<'_>) -> Result<i32, Error> {
        self.1.fill_window(self.handle().cast(), sql, args, only_readonly,
            |readonly| self.policy(readonly), fill)
    }
    pub(super) fn statement_cached(&self, sql: &[u16]) -> bool { self.1.contains(sql) }
    pub(super) fn integer(&self, sql: &[u16], args: &[Value<'_>], only_readonly: bool) -> Result<i64, Error> {
        self.1.integer(self.handle().cast(), sql, args, only_readonly, |readonly| self.policy(readonly))

    }
    pub(super) fn handle(&self) -> *mut c_void {
        unsafe { native_sqlite_connection_handle(self.0.get()).cast() }
    }
    pub(super) fn policy(&self, readonly: bool) -> Result<(), String> {
        apply_readonly_policy(readonly, unsafe { native_sqlite_connection_is_memory(self.0.get()) })
    }
    pub(super) fn close(&self) {
        self.1.clear(); // Statements must be finalized before closing their C++ engine owner.
        let raw = self.0.get();
        if !raw.is_null() {
            let mut error = String::new();
            let code = unsafe { native_sqlite_connection_close(raw, (&mut error as *mut String).cast(), failure) };
            if code != 0 { log::error!(target: "SQLiteConnection", "{error}"); }
            else { self.0.set(std::ptr::null_mut()); }
        }
    }
}
impl Drop for NativeConnection { fn drop(&mut self) { self.close(); } }
struct Policy(guard::Failure);
impl Drop for Policy {
    fn drop(&mut self) {
        if !self.0.payload.is_null() { if let Some(destroy) = self.0.destroy { unsafe { destroy(self.0.payload) }; } }
    }
}
fn apply_readonly_policy(readonly: bool, memory: bool) -> Result<(), String> {
    if memory { return Ok(()); }
    let value = Policy(thread_operation(if readonly { guard::Operation::Read } else { guard::Operation::Write }));
    if value.0.payload.is_null() { return Ok(()); }
    let mut bytes = Vec::<u8>::new();
    unsafe extern "C" fn receive(raw: *mut c_void, text: *const u8, size: usize) {
        if size != 0 { (*raw.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(text, size)); }
    }
    if let Some(describe) = value.0.describe {
        unsafe { describe(value.0.payload.cast_const(), (&mut bytes as *mut Vec<u8>).cast(), receive) };
    }
    Err(if bytes.is_empty() { "SQLiteConnection BlockGuard failure".to_owned() }
        else { String::from_utf8_lossy(&bytes).into_owned() })
}
fn execute(db: &NativeConnection, sql: &str, args: &[Value<'_>]) -> Result<(), Error> {
    db.1.execute(db.handle().cast(), &sql.to_utf16_vec(), args, false,
        |readonly| db.policy(readonly))
}
fn integer(db: &NativeConnection, sql: &str) -> Result<i64, Error> {
    db.1.integer(db.handle().cast(), &sql.to_utf16_vec(), &[], false,
        |readonly| db.policy(readonly))
}
fn text(db: &NativeConnection, sql: &str) -> Result<Option<Vec<u16>>, StatementFailure> {
    db.1.text(db.handle().cast(), &sql.to_utf16_vec(), &[], false,
        |readonly| db.policy(readonly))
}
fn pragma_text(db: &NativeConnection, sql: &str) -> Result<Option<String>, StatementFailure> {
    text(db, sql).map(|value| value.map(|units| String::from_utf16_lossy(&units)))
}
fn change_integer(db: &NativeConnection, name: &str, new: i64, returning: bool) -> Result<(), Error> {
    if integer(db, &format!("PRAGMA {name}"))? != new {
        let sql = format!("PRAGMA {name}={new}");
        if returning { integer(db, &sql)?; } else { execute(db, &sql, &[])?; }
    }
    Ok(())
}
fn canonical_sync(value: &str) -> &str {
    match value { "0" => "OFF", "1" => "NORMAL", "2" => "FULL", "3" => "EXTRA", value => value }
}
fn maybe_truncate_wal(db: &NativeConnection, path: &[u16]) -> Result<(), Error> {
    let threshold = super::global::wal_truncate_size()?;
    if threshold == 0 { return Ok(()); }
    let mut units = path.to_vec();
    units.extend("-wal".encode_utf16());
    let file = native_file_path_client::FilePath::new(Some(&units)).map_err(|e| e.to_string())?;
    if !file.is_file().map_err(|e| e.to_string())? { return Ok(()); }
    let size = file.length().map_err(|e| e.to_string())?;
    if size < threshold { return Ok(()); }
    log::info!(target: "SQLiteConnection", "{} {size} bytes: Bigger than {threshold}; truncating",
        String::from_utf16_lossy(&units));
    match text(db, "PRAGMA wal_checkpoint(TRUNCATE)") {
        Ok(_) => {},
        Err(error @ StatementFailure::Sqlite { .. }) =>
            log::warn!(target: "SQLiteConnection", "Failed to truncate the -wal file: {error}"),
        Err(error) => return Err(error),
    }
    Ok(())
}

fn configure(db: &NativeConnection, memory: bool, path_units: &[u16], wal_enabled: bool,
    legacy_wal: bool, readonly: bool,
    localized_collators: Option<&native_locale_client::LocaleValue>) -> Result<(), Error> {
    let path = String::from_utf16_lossy(path_units);
    if !readonly {
    if !memory { change_integer(db, "page_size", super::global::default_page_size()? as i64, false)?; }
    change_integer(db, "foreign_keys", 0, false)?;
    let journal = if memory { "MEMORY".to_owned() } else if wal_enabled { "WAL".to_owned() }
        else { super::global::default_journal_mode()? };
    if !journal.is_empty() {
        let old = pragma_text(db, "PRAGMA journal_mode")?
            .ok_or("null journal_mode")?;
        if !old.eq_ignore_ascii_case(&journal) {
            let changed = match pragma_text(db, &format!("PRAGMA journal_mode={journal}")) {
                Ok(value) => value.map_or(false, |v| v.eq_ignore_ascii_case(&journal)),
                Err(StatementFailure::Sqlite { code, .. }) if code & 0xff == rusqlite::ffi::SQLITE_BUSY => false,
                Err(error) => return Err(error),
            };
            if !changed { log::warn!(target: "SQLiteConnection", "Could not change the database journal mode of '{path}' from '{old}' to '{journal}' because the database is locked. Proceeding without changing the journal mode."); }
        }
    }
    // A global journal property naming WAL is not a captured explicit/legacy WAL flag.
    if wal_enabled && !memory { maybe_truncate_wal(db, path_units)?; }
    if !memory {
        let sync = if wal_enabled {
            if legacy_wal { super::compatibility_wal_sync_mode()? }
            else { Some(super::global::wal_sync_mode()?) }
        } else { Some(super::global::default_sync_mode()?) };
        let sync = sync.as_deref().unwrap_or("");
        if !sync.is_empty() {
            let old = pragma_text(db, "PRAGMA synchronous")?
                .ok_or("null synchronous")?;
            if !canonical_sync(&old).eq_ignore_ascii_case(canonical_sync(sync)) {
                execute(db, &format!("PRAGMA synchronous={sync}"), &[])?;
            }
        }
        change_integer(db, "journal_size_limit", super::global::journal_size_limit()? as i64, true)?;
        change_integer(db, "wal_autocheckpoint", super::global::wal_auto_checkpoint()? as i64, true)?;
    }
    }
    match localized_collators {
        None => Ok(()),
        Some(locale) => set_locale_from_configuration(db, path_units, readonly, locale),
    }
}
pub(super) fn set_locale_from_configuration(db: &NativeConnection, path_units: &[u16],
    readonly: bool, locale: &native_locale_client::LocaleValue) -> Result<(), Error> {
    let path = String::from_utf16_lossy(path_units);
    let units = locale.locale_string()?;
    let locale_name = modified_utf8(&units);
    let code = unsafe { register_localized_collators(db.handle().cast(), locale_name.as_ptr(), 0) };
    if code != 0 { return Err(super::statements::error(db.handle().cast())); }
    // SQLiteGlobal.checkDbWipe is false in this tree.
    if readonly { return Ok(()); }
    let result = (|| {
    execute(db, "CREATE TABLE IF NOT EXISTS android_metadata (locale TEXT)", &[])?;
    let old = text(db, "SELECT locale FROM android_metadata UNION SELECT NULL ORDER BY locale DESC LIMIT 1")
        ?;
    if old.as_deref() == Some(units.as_slice()) { return Ok(()); }
    execute(db, "BEGIN", &[])?;
    let result = (|| {
        execute(db, "DELETE FROM android_metadata", &[])?;
        execute(db, "INSERT INTO android_metadata (locale) VALUES(?)", &[Value::Text(&units)])?;
        execute(db, "REINDEX LOCALIZED", &[])
    })();
    execute(db, if result.is_ok() { "COMMIT" } else { "ROLLBACK" }, &[])?;
    result
    })();
    result.map_err(|error: Error| {
        if error.is_sqlite() { error } else {
            Error::SqliteCause { message: format!("Failed to change locale for db '{path}' to '{}'.",
                String::from_utf16_lossy(&units)), cause: Box::new(error) }
        }
    })
}

#[derive(Clone)]
pub(super) struct OpenConfiguration {
    pub(super) path: Vec<u16>,
    pub(super) wal_mode: i32,
    pub(super) readonly: bool,
    pub(super) legacy_wal: bool,
    pub(super) locale: native_locale_client::LocaleValue,
    pub(super) caller_open_flags: i32,
    low_ram: bool,
}
impl OpenConfiguration {
pub(super) fn open_flags(&self) -> i32 {
    self.caller_open_flags | 0x1000_0000 | if self.wal_mode == 2 { 0x2000_0000 } else { 0 }
        | if self.legacy_wal { i32::MIN } else { 0 }
        | if self.readonly { 1 } else { 0 }
}
pub(super) fn journal_mode(&self) -> Result<String, Error> {
    if self.readonly { Ok(String::new()) }
    else if self.in_memory() { Ok("MEMORY".to_owned()) }
    else if self.wal_mode == 2 || self.legacy_wal { Ok("WAL".to_owned()) }
    else { super::global::default_journal_mode() }
}
pub(super) fn new(path: &[u16], wal_mode: i32) -> Result<Self, Error> {
    Self::new_mode(path, wal_mode, false)
}
pub(super) fn new_mode(path: &[u16], wal_mode: i32, readonly: bool) -> Result<Self, Error> {
    Self::new_mode_with_flags(path, wal_mode, readonly, 0)
}
pub(super) fn new_mode_with_flags(path: &[u16], wal_mode: i32, readonly: bool,
    caller_open_flags: i32) -> Result<Self, Error> {
    if !(0..=2).contains(&wal_mode) { return Err(Error::Invalid("invalid SQLite WAL mode".to_owned())); }
    // SQLiteDatabaseConfiguration captures the original default Locale before other constructor effects.
    let locale = native_locale_client::LocaleValue::default_value().map_err(|e| e.to_string())?;
    let low_ram = crate::native_activity_manager_framework_client::is_low_ram_device_static()?;
    // SQLiteDatabase's constructor reads compatibility flags even after an explicit
    // OpenHelper WAL setter. Do not turn that setter into a lazy-initialization bypass.
    let legacy_wal = super::compatibility_wal_legacy_enabled()?;
    Ok(Self { path: path.to_vec(), wal_mode, readonly: readonly || caller_open_flags & 1 != 0,
        legacy_wal, locale, low_ram, caller_open_flags })
}
pub(super) fn no_localized_collators(&self) -> bool { self.caller_open_flags & 0x10 != 0 }
pub(super) fn in_memory(&self) -> bool {
    String::from_utf16_lossy(&self.path).eq_ignore_ascii_case(":memory:")
}
pub(super) fn open(&self) -> Result<NativeConnection, Error> {
    let path = &self.path;
    let low_ram = self.low_ram;
    let name = String::from_utf16_lossy(path);
    let memory = name.eq_ignore_ascii_case(":memory:");
    let native_path = modified_utf8(path);
    let (trace, profile) = debug_flags();
    let mut error: Option<Error> = None;
    // SQLiteDatabase's constructor re-adds the captured legacy flag independently of the
    // OpenHelper builder's earlier setter. Neither a reset nor a pool clone changes this bit.
    let explicit_wal = self.wal_mode == 2;
    let flags = self.open_flags();
    let raw = unsafe { native_sqlite_connection_open(native_path.as_ptr(), flags,
        native_path.as_ptr(), trace, profile, if low_ram { 0 } else { -1 }, if low_ram { 0 } else { -1 },
        (&mut error as *mut Option<Error>).cast(), open_failure) };
    if raw.is_null() { return Err(error.expect("SQLite open failure must provide its native exception")); }
    let owner = NativeConnection(std::cell::Cell::new(raw), super::statements::Cache::new());
    configure(&owner, memory, path, explicit_wal || self.legacy_wal,
        self.legacy_wal, self.readonly,
        if self.no_localized_collators() { None } else { Some(&self.locale) })?;
    Ok(owner)
}
fn open_helper_primary(&self) -> Result<NativeConnection, Error> {
    let owner = self.open()?;
    // SQLiteOpenHelper.getDatabaseLocked, not SQLiteConnection.open: do this once for
    // the database opening, never for a pool's later primary/non-primary replacement.
    if !self.in_memory() {
        let _ = crate::native_file_utils::set_permissions(&self.path, 0o660, -1, -1)
            .map_err(|e| e.to_string())?;
    }
    Ok(owner)
}
}
pub(super) unsafe fn write_error(output: *mut c_char, capacity: usize, text: &(impl std::fmt::Display + ?Sized)) {
    let text = text.to_string();
    if capacity == 0 || output.is_null() { return; }
    let length = text.len().min(capacity - 1);
    std::ptr::copy_nonoverlapping(text.as_ptr(), output.cast(), length);
    *output.add(length) = 0;
}
/// # Safety
/// Path is borrowed UTF-16; output/error buffers are valid. Success transfers the C++ connection.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_open_primary(path: *const u16, length: usize, wal_mode: i32,
    database: *mut *mut c_void, error: *mut c_char, capacity: usize) -> *mut c_void {
    if path.is_null() || database.is_null() { write_error(error, capacity, "invalid SQLite open input"); return std::ptr::null_mut(); }
    *database = std::ptr::null_mut();
    match OpenConfiguration::new(std::slice::from_raw_parts(path, length), wal_mode)
        .and_then(|configuration| configuration.open_helper_primary()) {
        Ok(owner) => { *database = owner.handle(); Box::into_raw(Box::new(owner)).cast() },
        Err(message) => { write_error(error, capacity, &message); std::ptr::null_mut() },
    }
}
/// # Safety
/// Unique Framework connection handle; all borrowed statements/connections must be released first.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_close_primary(raw: *mut c_void) { drop(Box::from_raw(raw.cast::<NativeConnection>())); }

/// # Safety
/// Live primary handle, borrowed non-null UTF-16 SQL, and valid result/error storage.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_primary_integer(raw: *mut c_void,
    sql: *const u16, length: usize, value: *mut i64, error: *mut c_char, capacity: usize) -> bool {
    match (*raw.cast::<NativeConnection>()).integer(std::slice::from_raw_parts(sql, length), &[], false) {
        Ok(result) => { *value = result; true }, Err(e) => { write_error(error, capacity, &e); false }
    }
}
/// # Safety
/// Live primary handle, borrowed UTF-16 SQL, and valid error storage.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_primary_execute(raw: *mut c_void,
    sql: *const u16, length: usize, error: *mut c_char, capacity: usize) -> bool {
    let owner = &*raw.cast::<NativeConnection>();
    match owner.1.execute(owner.handle().cast(), std::slice::from_raw_parts(sql, length),
        &[], false, |readonly| owner.policy(readonly)) {
        Ok(()) => true, Err(e) => { write_error(error, capacity, &e.to_string()); false }
    }
}
