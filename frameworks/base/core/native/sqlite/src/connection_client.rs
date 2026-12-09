// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SQLiteOpenHelper primary-connection lease; neither engine nor configuration is copied.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::ffi::{c_char, c_void, CStr};
use std::marker::PhantomData;
use std::rc::Rc;
extern "C" {
    fn native_framework_sqlite_open_primary(path: *const u16, length: usize, wal_mode: i32,
        database: *mut *mut c_void, error: *mut c_char, capacity: usize) -> *mut c_void;
    fn native_framework_sqlite_close_primary(owner: *mut c_void);
    fn native_framework_sqlite_primary_integer(owner: *mut c_void, sql: *const u16,
        length: usize, value: *mut i64, error: *mut c_char, capacity: usize) -> bool;
    fn native_framework_sqlite_primary_execute(owner: *mut c_void, sql: *const u16,
        length: usize, error: *mut c_char, capacity: usize) -> bool;
}
struct Owner(*mut c_void);
impl Drop for Owner {
    fn drop(&mut self) { unsafe { native_framework_sqlite_close_primary(self.0) }; }
}
/// Original OpenHelper WAL selection, resolved by the shared SQLite owner.
#[derive(Clone, Copy)]
#[repr(i32)]
pub enum WalMode {
    /// No explicit setter; the pre-Provider compatibility flags must already be initialized.
    Default = 0,
    /// Explicit false also removes legacy compatibility WAL.
    Disabled = 1,
    /// Explicit true uses WAL sync/truncation policy, independent of the default journal property.
    Enabled = 2,
}
/// Exclusive startup lease, not the general concurrent SQLiteDatabase/pool API.
/// Fields drop in declaration order: the borrowed Rust view/statements before the C++ owner.
pub struct PrimaryConnection {
    connection: rusqlite::Connection,
    _owner: Owner,
    _thread: PhantomData<Rc<()>>,
}
impl PrimaryConnection {
    /// SQLiteDatabase.getVersion through the connection's actual read policy.
    pub fn version(&self) -> Result<i32, String> {
        let sql: Vec<u16> = "PRAGMA user_version;".to_utf16_vec();
        let mut error = [0 as c_char; 1024];
        let mut value = 0;
        if unsafe { native_framework_sqlite_primary_integer(self._owner.0, sql.as_ptr(),
            sql.len(), &mut value, error.as_mut_ptr(), error.len()) } {
            Ok(value as i32)
        } else { Err(unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy().into_owned()) }
    }
    fn execute(&self, sql: &str) -> Result<(), String> {
        let sql: Vec<u16> = sql.to_utf16_vec();
        let mut error = [0 as c_char; 1024];
        if unsafe { native_framework_sqlite_primary_execute(self._owner.0, sql.as_ptr(), sql.len(),
            error.as_mut_ptr(), error.len()) } { Ok(()) }
        else { Err(unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy().into_owned()) }
    }
    /// SQLiteOpenHelper's version-zero creation transaction. The caller checked getVersion and
    /// retains this exclusive lease; the fixed DatabaseHelper callback cannot recursively borrow it.
    /// User version changes only after successful onCreate; failed callback/version write rolls back.
    pub fn create_version(&mut self, version: i32,
        create: impl FnOnce(&rusqlite::Connection) -> Result<(), String>) -> Result<(), String> {
        self.execute("BEGIN EXCLUSIVE;")?;
        let result = create(&self.connection).and_then(|()| self.execute(&format!("PRAGMA user_version={version};")));
        // Original finally semantics: endTransaction failure takes precedence over callback failure.
        self.execute(if result.is_ok() { "COMMIT;" } else { "ROLLBACK;" })?;
        result
    }
    /// Writable OpenHelper primary connection after compatibility-flag initialization.
    /// This lease does not supply pooling or idle timers.
    pub fn open(path: &[u16], wal_mode: WalMode) -> Result<Self, String> {
        let mut database = std::ptr::null_mut();
        let mut error = [0 as c_char; 1024];
        let owner = unsafe { native_framework_sqlite_open_primary(path.as_ptr(), path.len(), wal_mode as i32,
            &mut database, error.as_mut_ptr(), error.len()) };
        if owner.is_null() { return Err(unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy().into_owned()); }
        let owner = Owner(owner);
        if database.is_null() { return Err("SQLite owner returned no borrowed database".to_owned()); }
        let connection = unsafe { rusqlite::Connection::from_handle(database.cast()) }.map_err(|e| e.to_string())?;
        Ok(Self { connection, _owner: owner, _thread: PhantomData })
    }
    /// Borrow limited to this lease; its Drop invalidates borrowed-view interrupt handles first.
    pub fn connection(&mut self) -> &mut rusqlite::Connection { &mut self.connection }
}
