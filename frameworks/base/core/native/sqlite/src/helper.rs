// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SQLiteOpenHelper database access for the original named helpers.
//! Database-level corruption handling remains a separate, unfinished SQLiteDatabase boundary.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{database::Database, error::Error, helper_abi::Callbacks};
use native_monitor_client::Monitor;
#[cfg(native_framework_libcore)]
use crate::native_sqlite_runtime_client::{
    Database as PlatformDatabase, DatabaseError, OpenHelperCallbacks, OpenParams, WalMode,
};
use std::{cell::{Cell, RefCell}, ffi::c_void, sync::Arc};

fn default_downgrade(old: i32, new: i32) -> Error {
    Error::Sqlite {
        code: 0,
        message: format!("Can't downgrade database from version {old} to {new}"),
    }
}

/// Original SQLiteOpenHelper.onDowngrade default, retaining SQLiteException classification.
#[no_mangle]
pub extern "C" fn native_framework_sqlite_helper_default_downgrade(old: i32, new: i32) -> *mut c_void {
    default_downgrade(old, new).into_handle()
}

#[cfg(native_framework_libcore)]
pub(crate) fn platform_downgrade_error(old: i32, new: i32) -> DatabaseError {
    platform_error(default_downgrade(old, new))
}

enum CallbackOwner {
    Sdk(Callbacks),
    #[cfg(native_framework_libcore)]
    Rust(Box<dyn OpenHelperCallbacks>),
}
impl Drop for CallbackOwner {
    fn drop(&mut self) {
        match self {
            Self::Sdk(callbacks) => unsafe { (callbacks.drop)(callbacks.context); },
            #[cfg(native_framework_libcore)]
            Self::Rust(_) => {},
        }
    }
}

enum Callback { Configure, Create, Open, BeforeDelete }

struct Helper {
    monitor: Monitor,
    initializing: Cell<bool>,
    database: RefCell<Option<Arc<Database>>>,
    name: Vec<u16>,
    version: i32,
    minimum_version: i32,
    wal: Cell<i32>,
    idle_ms: Cell<i64>,
    // Original OpenParams.Builder's open flags; the initial constructor remains unchanged.
    open_flags: Cell<i32>,
    callbacks: CallbackOwner,
    // Resident Frame root outlives every APP callback, including callbacks.drop returning.
    // The callback object's own last Application field cannot provide that guarantee.
    source: Option<native_application_abi::Reference>,
}
// The original helper monitor serializes operations. Callbacks implement Send+Sync on the client.
unsafe impl Send for Helper {}
unsafe impl Sync for Helper {}
unsafe fn callback_result(ok: bool, error: *mut c_void,
    source: Option<&native_application_abi::Reference>) -> Result<(), Error> {
    if ok { Ok(()) } else {
        let mut error = *Box::from_raw(error.cast::<Error>());
        if let Some(source) = source { error.retain_callback_source(source); }
        Err(error)
    }
}
impl Helper {
    fn new(
        name: impl FnOnce() -> Vec<u16>, version: i32, minimum_version: i32, wal: i32, idle_ms: i64,
        callbacks: CallbackOwner, source: Option<native_application_abi::Reference>,
    ) -> Result<Box<Self>, Error> {
        if version < 1 {
            drop(callbacks);
            return Err(Error::Invalid(format!("Version must be >= 1, was {version}")));
        }
        // OpenParams.Builder starts at -1 (unset). The setter has a separate limit.
        if idle_ms < -1 {
            drop(callbacks);
            return Err(Error::Invalid("idle connection timeout cannot be negative".to_owned()));
        }
        Ok(Box::new(Self {
            monitor: Monitor::new(), initializing: Cell::new(false),
            database: RefCell::new(None), name: name(), version,
            minimum_version: minimum_version.max(0), wal: Cell::new(wal),
            idle_ms: Cell::new(idle_ms), open_flags: Cell::new(0), callbacks, source,
        }))
    }

    fn call(&self, operation: Callback, database: &Arc<Database>) -> Result<(), Error> {
        match &self.callbacks {
            CallbackOwner::Sdk(callbacks) => {
                let run = match operation {
                    Callback::Configure => callbacks.configure,
                    Callback::Create => callbacks.create,
                    Callback::Open => callbacks.open,
                    Callback::BeforeDelete => callbacks.before_delete,
                };
                let mut error = std::ptr::null_mut();
                unsafe { callback_result(run(callbacks.context, Arc::as_ptr(database).cast(),
                    &mut error), error, self.source.as_ref()) }
            }
            #[cfg(native_framework_libcore)]
            CallbackOwner::Rust(callbacks) => {
                let database = platform_database(database.clone());
                let result = match operation {
                    Callback::Configure => callbacks.on_configure(&database),
                    Callback::Create => callbacks.on_create(&database),
                    Callback::Open => callbacks.on_open(&database),
                    Callback::BeforeDelete => callbacks.on_before_delete(&database),
                };
                result.map_err(take_platform_error)
            }
        }
    }

    fn version_callback(&self, database: &Arc<Database>, version: i32) -> Result<(), Error> {
        if version == 0 { return self.call(Callback::Create, database); }
        let downgrade = version > self.version;
        match &self.callbacks {
            CallbackOwner::Sdk(callbacks) => {
                let run = if downgrade { callbacks.downgrade } else { callbacks.upgrade };
                let mut error = std::ptr::null_mut();
                unsafe { callback_result(run(callbacks.context, Arc::as_ptr(database).cast(),
                    version, self.version, &mut error), error, self.source.as_ref()) }
            }
            #[cfg(native_framework_libcore)]
            CallbackOwner::Rust(callbacks) => {
                let database = platform_database(database.clone());
                if downgrade {
                    callbacks.on_downgrade(&database, version, self.version)
                } else {
                    callbacks.on_upgrade(&database, version, self.version)
                }.map_err(take_platform_error)
            }
        }
    }

    fn database_path(&self) -> Result<Vec<u16>, Error> {
        match &self.callbacks {
            CallbackOwner::Sdk(callbacks) => {
                let mut path = Vec::<u16>::new();
                unsafe extern "C" fn receive(raw: *mut c_void, units: *const u16, length: usize) {
                    unsafe { *raw.cast::<Vec<u16>>() = std::slice::from_raw_parts(units, length).to_vec() };
                }
                let mut error = std::ptr::null_mut();
                unsafe { callback_result((callbacks.path)(callbacks.context,
                    self.name.as_ptr(), self.name.len(), (&mut path as *mut Vec<u16>).cast(),
                    receive, &mut error), error, self.source.as_ref())?; }
                Ok(path)
            }
            #[cfg(native_framework_libcore)]
            CallbackOwner::Rust(callbacks) => callbacks.database_path(&self.name).map_err(take_platform_error),
        }
    }

    fn database(&self, writable: bool) -> Result<Arc<Database>, Error> {
        let _guard = self.monitor.enter();
        let cached = self.database.borrow().clone();
        if let Some(database) = cached {
            if !database.is_open() { self.database.borrow_mut().take(); }
            else if !writable || !database.is_readonly() { return Ok(database); }
        }
        if self.initializing.replace(true) {
            return Err(Error::Original(native_throwable_sdk::illegal_state_message(Some(
                &"getDatabase called recursively".to_utf16_vec()))));
        }
        struct Finally<'a>(&'a Helper, Option<Arc<Database>>);
        impl Drop for Finally<'_> {
            fn drop(&mut self) {
                self.0.initializing.set(false);
                if let Some(database) = &self.1 {
                    let cached = self.0.database.borrow().clone();
                    if !cached.as_ref().map_or(false, |v| Arc::ptr_eq(v, database)) { database.close(); }
                }
            }
        }
        let mut finally = Finally(self, self.database.borrow().clone());
        let database = if let Some(database) = &finally.1 {
            database.reopen_readwrite()?;
            database.clone()
        } else {
        let path = self.database_path()?;
        let opened: Result<Arc<Database>, Error> = (|| {
            let database = Database::open_with_flags(&path, self.wal.get(), self.idle_ms.get(),
                false, self.open_flags.get())?;
            finally.1 = Some(database.clone());
            let _ = crate::native_file_utils::set_permissions(&path, 0o660, -1, -1)
                .map_err(|e| Error::Other(e.to_string()))?;
            Ok(database)
        })();
        match opened {
            Ok(database) => database,
            Err(e) if e.is_sqlite() && !writable => {
                log::error!(target: "SQLiteOpenHelper", "Couldn't open {} for writing (will try read-only): {}",
                    String::from_utf16_lossy(&self.name), e);
                Database::open_with_flags(&path, self.wal.get(), self.idle_ms.get(),
                    true, self.open_flags.get())?
            }
            Err(e) => return Err(e),
        }
        };
        finally.1 = Some(database.clone());
        self.call(Callback::Configure, &database)?;
        let version = database.version()?;
        if version != self.version {
            if database.is_readonly() {
                return Err(Error::Sqlite { code: 1, message: format!(
                    "Can't upgrade read-only database from version {} to {}: {}",
                    database.version()?, self.version, String::from_utf16_lossy(&self.name)) });
            }
            if version > 0 && version < self.minimum_version {
                // Original order: File(db.path), callback, close, delete, then recursively
                // reopen while the same Helper monitor is held. Finally still owns old db.
                let file = native_file_path_client::FilePath::new(Some(&database.path))
                    .map_err(super::database::file_error)?;
                self.call(Callback::BeforeDelete, &database)?;
                database.close();
                if super::database::delete_database(&file)? {
                    self.initializing.set(false);
                    return self.database(writable);
                }
                return Err(Error::Original(native_throwable_sdk::illegal_state_message(Some(
                    &format!("Unable to delete obsolete database {} with version {}",
                        String::from_utf16_lossy(&self.name), version).to_utf16_vec()))));
            }
            database.begin_exclusive()?;
            let result = (|| {
                self.version_callback(&database, version)?;
                database.execute_schema(&format!("PRAGMA user_version = {}", self.version)
                    .to_utf16_vec())?;
                database.successful()
            })();
            // Java finally: endTransaction failure takes precedence over the callback error.
            database.end()?;
            result?;
        }
        self.call(Callback::Open, &database)?;
        if database.is_readonly() {
            log::warn!(target: "SQLiteOpenHelper", "Opened {} in read-only mode",
                String::from_utf16_lossy(&self.name));
        }
        *self.database.borrow_mut() = Some(database.clone());
        Ok(database)
    }
    fn close(&self) -> Result<(), Error> {
        let _guard = self.monitor.enter();
        if self.initializing.get() { return Err(Error::Original(native_throwable_sdk::illegal_state_message(Some(
            &"Closed during initialization".to_utf16_vec())))); }
        let database = self.database.borrow().clone();
        if let Some(database) = database {
            if database.is_open() { database.close(); self.database.borrow_mut().take(); }
        }
        Ok(())
    }
    fn set_open_params(&self, flags: i32) -> Result<(), Error> {
        let _guard = self.monitor.enter();
        let database = self.database.borrow().clone();
        if database.as_ref().map_or(false, |database| database.is_open()) {
            return Err(Error::Original(native_throwable_sdk::illegal_state_message(Some(
                &"OpenParams cannot be set after opening the database".to_utf16_vec()))));
        }
        // setOpenParams copies the immutable parameters to its new Builder, then
        // setOpenParamsBuilder always adds CREATE_IF_NECESSARY. The reached
        // NoLocaleSQLiteHelper builder has default lookaside/journal/sync/timeout.
        self.open_flags.set(flags | 0x1000_0000);
        self.wal.set(if flags & 0x2000_0000 != 0 { 2 } else { 1 });
        self.idle_ms.set(-1);
        Ok(())
    }
    fn set_wal(&self, enabled: bool) -> Result<(), Error> {
        let _guard = self.monitor.enter();
        if (self.wal.get() == 2) != enabled {
            let database = self.database.borrow().clone();
            if let Some(database) = database {
                if database.is_open() && !database.is_readonly() { database.set_wal(enabled)?; }
            }
        }
        // OpenParams.Builder removes legacy compatibility WAL even when the explicit
        // enabled bit was already equal. Existing open DB follows the original guard above.
        self.wal.set(if enabled { 2 } else { 1 });
        let flags = self.open_flags.get() & i32::MAX;
        self.open_flags.set(if enabled { flags | 0x2000_0000 } else { flags & !0x2000_0000 });
        Ok(())
    }
    fn set_idle_timeout(&self, timeout: i64) -> Result<(), Error> {
        let _guard = self.monitor.enter();
        let database = self.database.borrow().clone();
        if database.as_ref().map_or(false, |database| database.is_open()) {
            return Err(Error::Original(native_throwable_sdk::illegal_state_message(Some(
                &"Connection timeout setting cannot be changed after opening the database"
                    .to_utf16_vec()))));
        }
        if timeout < 0 {
            return Err(Error::Original(native_throwable_sdk::illegal_argument_message(Some(
                &"idle connection timeout cannot be negative".to_utf16_vec()))));
        }
        self.idle_ms.set(timeout);
        Ok(())
    }
}
impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.close();
        self.database.get_mut().take();
    }
}
/// # Safety
/// Named helper parameters and owned callback table. Ownership transfers even on constructor error.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_helper_new(name: *const u16, length: usize,
    version: i32, minimum_version: i32, wal: i32, idle_ms: i64, callbacks: Callbacks,
    source: *const native_application_abi::Reference, error: *mut *mut c_void) -> *mut c_void {
    // Copy the same resident source before the callback object can be released on invalid input.
    let source = source.as_ref().cloned();
    let name = || unsafe { std::slice::from_raw_parts(name, length).to_vec() };
    match Helper::new(name, version, minimum_version, wal, idle_ms, CallbackOwner::Sdk(callbacks), source) {
        Ok(helper) => Box::into_raw(helper).cast(),
        Err(failure) => { *error = failure.into_handle(); std::ptr::null_mut() }
    }
}

#[cfg(native_framework_libcore)]
fn platform_error(error: Error) -> DatabaseError {
    unsafe { DatabaseError::from_owned(error.into_handle()) }
}

#[cfg(native_framework_libcore)]
fn take_platform_error(error: DatabaseError) -> Error {
    unsafe { *Box::from_raw(error.into_owned().cast::<Error>()) }
}

#[cfg(native_framework_libcore)]
fn platform_database(database: Arc<Database>) -> PlatformDatabase {
    // The SDK view takes one original Arc reference. It leaves closing to this helper.
    unsafe { PlatformDatabase::from_helper_owned(Arc::into_raw(database).cast()) }
}

/// The same SQLiteOpenHelper used directly by Rust platform subclasses.
#[cfg(native_framework_libcore)]
pub struct PlatformHelper(Box<Helper>);

#[cfg(native_framework_libcore)]
impl PlatformHelper {
    /// Creates the original lazy helper. Its Context path is read on the first open.
    pub fn new<T: OpenHelperCallbacks>(
        name: &[u16], version: i32, wal: WalMode, idle_ms: i64, callbacks: T,
    ) -> Result<Self, DatabaseError> {
        Helper::new(|| name.to_vec(), version, 0, wal as i32, idle_ms,
            CallbackOwner::Rust(Box::new(callbacks)), None).map(Self).map_err(platform_error)
    }

    /// Returns the original cached database or opens it with the readable fallback.
    pub fn readable(&self) -> Result<PlatformDatabase, DatabaseError> {
        self.0.database(false).map(platform_database).map_err(platform_error)
    }

    /// Opens or upgrades this same database object to a writable connection.
    pub fn writable(&self) -> Result<PlatformDatabase, DatabaseError> {
        self.0.database(true).map(platform_database).map_err(platform_error)
    }

    /// Closes the original cached database under the helper monitor.
    pub fn close(&self) -> Result<(), DatabaseError> { self.0.close().map_err(platform_error) }

    /// Applies the original nullable OpenParams setter before the first open.
    pub fn set_open_params(&self, params: Option<&OpenParams>) -> Result<(), DatabaseError> {
        let params = params.ok_or_else(|| platform_error(
            Error::Original(native_throwable_sdk::null_pointer_failure())))?;
        self.0.set_open_params(params.flags).map_err(platform_error)
    }

    /// Sets the original connection timeout while the database is closed.
    pub fn set_idle_connection_timeout(&self, timeout: i64) -> Result<(), DatabaseError> {
        self.0.set_idle_timeout(timeout).map_err(platform_error)
    }

    /// Sets WAL on the same helper, including the original open-database path.
    pub fn set_write_ahead_logging_enabled(&self, enabled: bool) -> Result<(), DatabaseError> {
        self.0.set_wal(enabled).map_err(platform_error)
    }
}
/// Original setOpenParams for the immutable default-Builder parameters reached by Launcher.
/// # Safety
/// raw is the same live SQLiteOpenHelper and error transfers the actual database failure.
// API: M:android.database.sqlite.SQLiteOpenHelper#setOpenParams(android.database.sqlite.SQLiteDatabase.OpenParams)
#[no_mangle]
pub unsafe extern "C" fn native_sqlite_helper_set_open_params(raw: *const c_void,
    present: bool, flags: i32, error: *mut *mut c_void) -> bool {
    let result = if !present {
        Err(Error::Original(native_throwable_sdk::null_pointer_failure()))
    } else { (*raw.cast::<Helper>()).set_open_params(flags) };
    match result {
        Ok(()) => true,
        Err(original) => { error.write(original.into_handle()); false },
    }
}
/// Original OpenHelper.setIdleConnectionTimeout, after the caller's preceding setters.
/// # Safety
/// raw is the live original helper and error is writable for a transferred database error.
// API: M:android.database.sqlite.SQLiteOpenHelper#setIdleConnectionTimeout(long)
#[no_mangle]
pub unsafe extern "C" fn native_sqlite_helper_set_idle_timeout(raw: *const c_void, timeout: i64,
    error: *mut *mut c_void) -> bool {
    match (*raw.cast::<Helper>()).set_idle_timeout(timeout) {
        Ok(()) => true, Err(failure) => { *error = failure.into_handle(); false },
    }
}
/// Original setter after constructor fields, preserving lazy open and cached database identity.
/// # Safety
/// Helper and writable error output are live through the synchronous same-owner call.
// API: M:android.database.sqlite.SQLiteOpenHelper#setWriteAheadLoggingEnabled(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_sqlite_helper_set_wal(raw: *const c_void, enabled: bool,
    error: *mut *mut c_void) -> bool {
    match (*raw.cast::<Helper>()).set_wal(enabled) {
        Ok(()) => true, Err(original) => { error.write(original.into_handle()); false },
    }
}
/// # Safety
/// Live helper; returns an owned database object reference. Helper retains SQLiteClosable ownership.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_helper_readable(raw: *mut c_void,
    error: *mut *mut c_void) -> *const c_void {
    match (*raw.cast::<Helper>()).database(false) {
        Ok(database) => Arc::into_raw(database).cast(),
        Err(e) => { *error = e.into_handle(); std::ptr::null() }
    }
}
/// # Safety
/// Live helper; returns an owned view of its database, including an in-place readonly reopen.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_helper_writable(raw: *mut c_void,
    error: *mut *mut c_void) -> *const c_void {
    match (*raw.cast::<Helper>()).database(true) {
        Ok(database) => Arc::into_raw(database).cast(),
        Err(e) => { *error = e.into_handle(); std::ptr::null() }
    }
}
/// # Safety
/// Live helper and writable error output.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_helper_close(raw: *mut c_void,
    error: *mut *mut c_void) -> bool {
    match (*raw.cast::<Helper>()).close() {
        Ok(()) => true, Err(e) => { *error = e.into_handle(); false }
    }
}
/// # Safety
/// Consumes the helper; no concurrent operation may be using it.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_helper_drop(raw: *mut c_void) {
    drop(Box::from_raw(raw.cast::<Helper>()));
}
