// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SQLiteOpenHelper contract and SDK adapter.
use super::{Database, DatabaseError};

/// Immutable default-Builder OpenParams reached by NoLocaleSQLiteHelper. These
/// fields are a value projection, not a copied database/helper or open operation.
/// Other OpenParams setters are not introduced by this selected constructor path.
pub struct OpenParams { pub(crate) flags: i32 }

/// The original reached new Builder/addOpenFlags/build sequence. No engine,
/// Context, exception factory, callback or native resource is owned by this value.
#[derive(Default)]
pub struct OpenParamsBuilder { flags: i32 }
impl OpenParamsBuilder {
    /// Original default constructor.
    pub fn new() -> Self { Self::default() }
    /// Original bitwise OR and same-builder return.
    pub fn add_open_flags(&mut self, flags: i32) -> &mut Self { self.flags |= flags; self }
    /// Immutable snapshot of this original Builder's current flags.
    pub fn build(&self) -> OpenParams { OpenParams { flags: self.flags } }
}
/// The original subclass callbacks, executed synchronously under the shared helper monitor.
/// Implementations must not panic through the C ABI. Context path resolution stays in Context.
pub trait OpenHelperCallbacks: Send + Sync + 'static {
    /// Resolves the original named database via its Context.getDatabasePath.
    fn database_path(&self, name: &[u16]) -> Result<Vec<u16>, DatabaseError>;
    /// Default SQLiteOpenHelper.onConfigure has no effects.
    fn on_configure(&self, _database: &Database) -> Result<(), DatabaseError> { Ok(()) }
    /// The subclass's real schema creation, not a recovery-only version guard.
    fn on_create(&self, database: &Database) -> Result<(), DatabaseError>;
    /// Original upgrade callback.
    fn on_upgrade(&self, database: &Database, old: i32, new: i32) -> Result<(), DatabaseError>;
    /// Original downgrade callback.
    fn on_downgrade(&self, _database: &Database, old: i32, new: i32) -> Result<(), DatabaseError> {
        #[cfg(native_framework_libcore)]
        let error = crate::native_sqlite_runtime::helper::platform_downgrade_error(old, new);
        #[cfg(not(native_framework_libcore))]
        let error = sdk::downgrade_error(old, new);
        Err(error)
    }
    /// Default SQLiteOpenHelper.onOpen has no effects.
    fn on_open(&self, _database: &Database) -> Result<(), DatabaseError> { Ok(()) }
    /// Default SQLiteOpenHelper.onBeforeDelete has no effects.
    fn on_before_delete(&self, _database: &Database) -> Result<(), DatabaseError> { Ok(()) }
}
#[cfg(native_framework_libcore)]
pub use crate::native_sqlite_runtime::helper::PlatformHelper as OpenHelper;
#[cfg(not(native_framework_libcore))]
pub use sdk::OpenHelper;

#[cfg(not(native_framework_libcore))]
mod sdk {
    use super::{Database, DatabaseError, OpenHelperCallbacks, OpenParams};
    use crate::native_sqlite_runtime_client::{WalMode, helper_abi::{Callbacks, PathSink}};
    use std::{ffi::c_void, ptr::NonNull};

    extern "C" {
        fn native_framework_sqlite_helper_default_downgrade(old: i32, new: i32) -> *mut c_void;
        fn native_framework_sqlite_helper_new(name: *const u16, length: usize, version: i32, minimum_version: i32,
            wal: i32, idle_ms: i64, callbacks: Callbacks, source: *const native_application_abi::Reference,
            error: *mut *mut c_void) -> *mut c_void;
        fn native_framework_sqlite_helper_readable(raw: *mut c_void, error: *mut *mut c_void) -> *const c_void;
        fn native_framework_sqlite_helper_writable(raw: *mut c_void, error: *mut *mut c_void) -> *const c_void;
        fn native_framework_sqlite_helper_close(raw: *mut c_void, error: *mut *mut c_void) -> bool;
        fn native_framework_sqlite_helper_drop(raw: *mut c_void);
        fn native_sqlite_helper_set_wal(raw: *const c_void, enabled: bool, error: *mut *mut c_void) -> bool;
        fn native_sqlite_helper_set_idle_timeout(raw: *const c_void, timeout: i64, error: *mut *mut c_void) -> bool;
        fn native_sqlite_helper_set_open_params(raw: *const c_void, present: bool, flags: i32,
            error: *mut *mut c_void) -> bool;
    }
    pub(super) fn downgrade_error(old: i32, new: i32) -> DatabaseError {
        unsafe { DatabaseError::from_owned(native_framework_sqlite_helper_default_downgrade(old, new)) }
    }

    unsafe fn result(value: Result<(), DatabaseError>, error: *mut *mut c_void) -> bool {
        match value { Ok(()) => true, Err(e) => { *error = e.into_owned(); false } }
    }
    unsafe extern "C" fn path<T: OpenHelperCallbacks>(raw: *mut c_void, name: *const u16, length: usize,
        context: *mut c_void, receive: PathSink, error: *mut *mut c_void) -> bool {
        result((*raw.cast::<T>()).database_path(std::slice::from_raw_parts(name, length)).map(|path| {
            receive(context, path.as_ptr(), path.len());
        }), error)
    }
    unsafe extern "C" fn configure<T: OpenHelperCallbacks>(raw: *mut c_void, database: *const c_void,
        error: *mut *mut c_void) -> bool {
        result((*raw.cast::<T>()).on_configure(&Database::from_borrowed(database)), error)
    }
    unsafe extern "C" fn create<T: OpenHelperCallbacks>(raw: *mut c_void, database: *const c_void,
        error: *mut *mut c_void) -> bool {
        result((*raw.cast::<T>()).on_create(&Database::from_borrowed(database)), error)
    }
    unsafe extern "C" fn upgrade<T: OpenHelperCallbacks>(raw: *mut c_void, database: *const c_void,
        old: i32, new: i32, error: *mut *mut c_void) -> bool {
        result((*raw.cast::<T>()).on_upgrade(&Database::from_borrowed(database), old, new), error)
    }
    unsafe extern "C" fn downgrade<T: OpenHelperCallbacks>(raw: *mut c_void, database: *const c_void,
        old: i32, new: i32, error: *mut *mut c_void) -> bool {
        result((*raw.cast::<T>()).on_downgrade(&Database::from_borrowed(database), old, new), error)
    }
    unsafe extern "C" fn open<T: OpenHelperCallbacks>(raw: *mut c_void, database: *const c_void,
        error: *mut *mut c_void) -> bool {
        result((*raw.cast::<T>()).on_open(&Database::from_borrowed(database)), error)
    }
    // API: M:android.database.sqlite.SQLiteOpenHelper#onBeforeDelete(android.database.sqlite.SQLiteDatabase)
    unsafe extern "C" fn before_delete<T: OpenHelperCallbacks>(raw: *mut c_void, database: *const c_void,
        error: *mut *mut c_void) -> bool {
        result((*raw.cast::<T>()).on_before_delete(&Database::from_borrowed(database)), error)
    }
    unsafe extern "C" fn destroy<T: OpenHelperCallbacks>(raw: *mut c_void) { drop(Box::from_raw(raw.cast::<T>())); }
    /// Named helper with original version/minimumSupportedVersion and pre-open WAL/idle parameters.
    /// Readable/writable calls share the same database; no arbitrary reconfiguration API.
    pub struct OpenHelper(NonNull<c_void>);
    unsafe impl Send for OpenHelper {}
    unsafe impl Sync for OpenHelper {}
    impl OpenHelper {
        /// Original setOpenParams, including null-before-lock and already-open rejection.
        /// Only default lookaside/journal/sync/timeout Builder parameters are constructed
        /// by the selected SDK above; no extra configuration is silently discarded.
        pub fn set_open_params(&self, params: Option<&OpenParams>) -> Result<(), DatabaseError> {
            let mut error = std::ptr::null_mut();
            let ok = unsafe { native_sqlite_helper_set_open_params(self.0.as_ptr(), params.is_some(),
                params.map_or(0, |params| params.flags), &mut error) };
            if ok { Ok(()) } else { Err(unsafe { DatabaseError::from_owned(error) }) }
        }
        /// Original post-constructor setter; an already-open helper throws before validating timeout.
        pub fn set_idle_connection_timeout(&self, timeout: i64) -> Result<(), DatabaseError> {
            let mut error = std::ptr::null_mut();
            if unsafe { native_sqlite_helper_set_idle_timeout(self.0.as_ptr(), timeout, &mut error) } { Ok(()) }
            else { Err(unsafe { DatabaseError::from_owned(error) }) }
        }
        /// Original post-constructor WAL setter, before or after the actual lazy database open.
        pub fn set_write_ahead_logging_enabled(&self, enabled: bool) -> Result<(), DatabaseError> {
            let mut error = std::ptr::null_mut();
            if unsafe { native_sqlite_helper_set_wal(self.0.as_ptr(), enabled, &mut error) } { Ok(()) }
            else { Err(unsafe { DatabaseError::from_owned(error) }) }
        }
        /// Construction is lazy: Context path and database I/O occur only on readable().
        pub fn new<T: OpenHelperCallbacks>(name: &[u16], version: i32, wal: WalMode, idle_ms: i64,
            callbacks: T) -> Result<Self, DatabaseError> {
            Self::new_with_source(name, version, wal, idle_ms, callbacks, None)
        }
        /// Same constructor/owner with the actual supplying Application kept in resident Frame
        /// until all callbacks and the final callback-object release have returned. This is not
        /// a second database or helper; callback failures retain this root when they escape.
        pub fn new_with_source<T: OpenHelperCallbacks>(name: &[u16], version: i32, wal: WalMode,
            idle_ms: i64, callbacks: T, source: Option<&native_application_abi::Reference>)
            -> Result<Self, DatabaseError> {
            Self::new_with_minimum_version_and_source(name, version, 0, wal, idle_ms, callbacks, source)
        }
        /// Original minimumSupportedVersion constructor. Obsolete nonempty databases invoke
        /// onBeforeDelete and the shared SQLiteDatabase.deleteDatabase/reopen path, not APP SQL.
        pub fn new_with_minimum_version_and_source<T: OpenHelperCallbacks>(name: &[u16], version: i32,
            minimum_version: i32, wal: WalMode, idle_ms: i64, callbacks: T,
            source: Option<&native_application_abi::Reference>) -> Result<Self, DatabaseError> {
            let callbacks = Callbacks { context: Box::into_raw(Box::new(callbacks)).cast(),
                path: path::<T>, configure: configure::<T>, create: create::<T>, upgrade: upgrade::<T>,
                downgrade: downgrade::<T>, open: open::<T>, before_delete: before_delete::<T>, drop: destroy::<T> };
            let mut error = std::ptr::null_mut();
            let raw = unsafe { native_framework_sqlite_helper_new(name.as_ptr(), name.len(), version, minimum_version,
                wal as i32, idle_ms, callbacks, source.map_or(std::ptr::null(), |source| source), &mut error) };
            NonNull::new(raw).map(Self).ok_or_else(|| unsafe { DatabaseError::from_owned(error) })
        }
        /// Returns the same database identity while open; dropping this view does not close the helper.
        pub fn readable(&self) -> Result<Database, DatabaseError> {
            let mut error = std::ptr::null_mut();
            let raw = unsafe { native_framework_sqlite_helper_readable(self.0.as_ptr(), &mut error) };
            if raw.is_null() { Err(unsafe { DatabaseError::from_owned(error) }) }
            else { Ok(unsafe { Database::from_helper_owned(raw) }) }
        }
        /// Obtains write access, reopening a cached readonly database in place without changing identity.
        pub fn writable(&self) -> Result<Database, DatabaseError> {
            let mut error = std::ptr::null_mut();
            let raw = unsafe { native_framework_sqlite_helper_writable(self.0.as_ptr(), &mut error) };
            if raw.is_null() { Err(unsafe { DatabaseError::from_owned(error) }) }
            else { Ok(unsafe { Database::from_helper_owned(raw) }) }
        }
        /// Original synchronized close; rejects recursive closure during initialization.
        pub fn close(&self) -> Result<(), DatabaseError> {
            let mut error = std::ptr::null_mut();
            if unsafe { native_framework_sqlite_helper_close(self.0.as_ptr(), &mut error) } { Ok(()) }
            else { Err(unsafe { DatabaseError::from_owned(error) }) }
        }
    }
    impl Drop for OpenHelper {
        fn drop(&mut self) { unsafe { native_framework_sqlite_helper_drop(self.0.as_ptr()); } }
    }
}
