// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SQLiteGlobal and SQLiteCompatibilityWalFlags process fields.
//! SQLiteConnection configuration consumes these fields; no database/pool authority lives here.

#[cfg(not(native_framework_libcore))]
extern crate self as native_sqlite_runtime;
#[cfg(not(native_framework_libcore))]
extern crate native_key_value_list_parser;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::ffi::c_void;
use std::sync::{atomic::{AtomicBool, AtomicI64, Ordering}, RwLock};
mod global;
mod memory;
mod connection;
mod pool;
mod statements;
mod statement;
mod statement_exports;
#[cfg(target_os = "android")]
mod insert_helper;
#[cfg(target_os = "android")]
pub use insert_helper::{native_framework_sqlite_insert_helper_new,
    native_framework_sqlite_insert_helper_insert, native_framework_sqlite_insert_helper_drop};
mod error;
pub(crate) mod bind_abi;
mod window;
mod session;
mod transaction;
mod database;
mod database_mutations;
pub(crate) mod database_abi;
mod database_exports;
#[cfg(native_framework_libcore)]
pub(crate) use database_exports::{
    native_framework_sqlite_cursor_blob,
    native_framework_sqlite_cursor_column,
    native_framework_sqlite_cursor_count,
    native_framework_sqlite_cursor_long,
    native_framework_sqlite_cursor_type,
    native_framework_sqlite_database_insert_ignore,
    native_framework_sqlite_database_update,
};
mod configuration_exports;
#[cfg(target_os = "android")]
mod content_values_sql;
#[cfg(target_os = "android")]
pub use content_values_sql::{native_sqlite_database_insert_content_values, native_sqlite_database_update_content_values,
    native_framework_sqlite_database_insert_values};
pub(crate) mod helper;
mod helper_abi;
mod cursor;
#[cfg(target_os = "android")]
mod query_builder;
#[cfg(target_os = "android")]
pub use query_builder::{native_sqlite_query_builder_sdk_new, native_sqlite_query_builder_sdk_set_strict};
#[cfg(target_os = "android")]
mod public_cursor;
#[cfg(target_os = "android")]
mod cursor_exceptions;

/// Original CursorWindow/SQLite exception readers used by sibling Framework bulk adaptors.
/// These are pure same-product functions, not a provider registration or new ABI bridge.
#[cfg(target_os = "android")]
pub fn cursor_wire_owners() -> crate::native_database_cursor::protocol::WireOwners {
    fn read(parcel: &binder::binder_impl::BorrowedParcel<'_>)
        -> Result<std::sync::Arc<dyn crate::native_database_cursor::contract::CursorWindow>, crate::native_database_cursor::contract::CursorFailure> {
        window::Window::read_from_parcel(parcel).map(|window| window.acquired_object())
            .map_err(error::Error::into_cursor_failure)
    }
    fn create(name: &[u16])
        -> Result<std::sync::Arc<dyn crate::native_database_cursor::contract::CursorWindow>, crate::native_database_cursor::contract::CursorFailure> {
        window::Window::new(name).map(|window| window.acquired_object()).map_err(error::Error::into_cursor_failure)
    }
    crate::native_database_cursor::protocol::WireOwners { window: read, exception: cursor_exceptions::reader_exception,
        new_window: create }
}
mod resource_ids { include!(concat!(env!("OUT_DIR"), "/sqlite_resource_ids.rs")); }

// SQLiteGlobal.sDefaultSyncMode: nullable volatile String, independent of compatibility WAL.
static DEFAULT_SYNC_MODE: RwLock<Option<String>> = RwLock::new(None);

// SQLiteCompatibilityWalFlags' five independent volatile fields. The String lock protects
// only its immutable value/lease: no Settings, Binder, logging or other field is locked with it.
static COMPAT_INITIALIZED: AtomicBool = AtomicBool::new(false);
static LEGACY_COMPATIBILITY_WAL_ENABLED: AtomicBool = AtomicBool::new(false);
static COMPAT_WAL_SYNC_MODE: RwLock<Option<String>> = RwLock::new(None);
static COMPAT_TRUNCATE_SIZE: AtomicI64 = AtomicI64::new(-1);
static COMPAT_CALLING_GLOBAL_SETTINGS: AtomicBool = AtomicBool::new(false);

/// Original SQLiteCompatibilityWalFlags.reset, called by SystemServer after providers.
/// Existing database configurations retain their original captured open flags.
pub fn compatibility_wal_reset() {
    COMPAT_INITIALIZED.store(false, Ordering::SeqCst);
    LEGACY_COMPATIBILITY_WAL_ENABLED.store(false, Ordering::SeqCst);
    *COMPAT_WAL_SYNC_MODE.write().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    // The original reset deliberately leaves truncate size and the recursion flag alone.
}

fn compatibility_wal_legacy_enabled() -> Result<bool, error::Error> {
    compatibility_wal_init_if_needed()?;
    Ok(LEGACY_COMPATIBILITY_WAL_ENABLED.load(Ordering::SeqCst))
}

fn compatibility_wal_sync_mode() -> Result<Option<String>, error::Error> {
    compatibility_wal_init_if_needed()?;
    if !LEGACY_COMPATIBILITY_WAL_ENABLED.load(Ordering::SeqCst) {
        let message: Vec<u16> = "isLegacyCompatibilityWalEnabled() == false".to_utf16_vec();
        return Err(error::Error::Original(native_throwable_sdk::illegal_state_message(Some(&message))));
    }
    Ok(COMPAT_WAL_SYNC_MODE.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone())
}

fn compatibility_wal_truncate_size() -> Result<i64, error::Error> {
    compatibility_wal_init_if_needed()?;
    Ok(COMPAT_TRUNCATE_SIZE.load(Ordering::SeqCst))
}

fn compatibility_wal_init_if_needed() -> Result<(), error::Error> {
    if COMPAT_INITIALIZED.load(Ordering::SeqCst)
        || COMPAT_CALLING_GLOBAL_SETTINGS.load(Ordering::SeqCst) { return Ok(()); }
    #[cfg(target_os = "android")]
    {
        let current = crate::native_activity_thread_current_abi::Current::get();
        let application = if current.is_some() {
            crate::native_activity_thread_package_manager::current_application_lease()
        } else { None };
        let flags = if let Some(application) = &application {
            struct Finally;
            impl Drop for Finally {
                fn drop(&mut self) { COMPAT_CALLING_GLOBAL_SETTINGS.store(false, Ordering::SeqCst); }
            }
            // This is the original process-wide recursion flag, not a lock or thread-local.
            // In particular a concurrent/recursive getter may observe partially assigned fields.
            COMPAT_CALLING_GLOBAL_SETTINGS.store(true, Ordering::SeqCst);
            let result = {
                let _finally = Finally;
                application_flags(application)
            };
            result?
        } else {
            crate::native_log_output::warning(crate::native_log_output::MAIN, "SQLiteCompatibilityWalFlags",
                "Cannot read global setting sqlite_compatibility_wal_flags - Application state not available");
            None
        };
        // The finally above runs before parsing and on every Settings failure, permitting retry.
        compatibility_wal_init(flags.as_deref())
    }
    #[cfg(not(target_os = "android"))]
    {
        // Preserve the existing Host boundary; it has no Android Application/Settings producer.
        Err(error::Error::Invalid("SQLiteCompatibilityWalFlags Host Settings initialization is not connected".to_owned()))
    }
}

#[cfg(target_os = "android")]
fn application_flags(application: &crate::native_activity_thread_package_manager::CurrentApplicationLease)
    -> Result<Option<String>, error::Error> {
    // The existing Application callback returns its actual attached base Context, never the
    // unrelated system Context or a copied resolver/provider map. No publication lock is held.
    let context = application.context();
    // API: M:android.content.Context#getContentResolver()
    unsafe extern "C" fn receive(out: *mut c_void, resolver: native_application_abi::ContentResolver) {
        *out.cast::<Option<native_content_resolver_sdk::ContentResolverClient>>() = Some(
            native_content_resolver_sdk::ContentResolverClient::from_owned(resolver));
    }
    let (mut resolver, mut failure) = (None, std::ptr::null_mut());
    let code = unsafe { (context.content_resolver)(context.object.as_ptr(),
        (&mut resolver as *mut Option<native_content_resolver_sdk::ContentResolverClient>).cast(), receive,
        &mut failure) };
    if !failure.is_null() {
        return Err(error::Error::Original(unsafe {
            native_handler_runtime::CallbackFailure::from_owned_handle(failure) }));
    }
    if code != 0 {
        return Err(error::Error::Original(native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,
                "Context resolver failed without its owned failure"))));
    }
    let user = unsafe { (context.user_id)(context.object.as_ptr()) };
    let settings = native_settings_app_sdk::NativeAppContextSettingsClient::from_resolver_client(
        resolver.ok_or_else(|| error::Error::Original(native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,
                "Context resolver success omitted its original reference"))))?, user)
        .map_err(|failure| error::Error::Original(failure.into_callback_failure()))?;
    settings.global_string("sqlite_compatibility_wal_flags")
        .map_err(|failure| error::Error::Original(failure.into_callback_failure()))
}

#[cfg(target_os = "android")]
fn compatibility_wal_init(flags: Option<&str>) -> Result<(), error::Error> {
    let Some(flags) = flags.filter(|value| !value.is_empty()) else {
        COMPAT_INITIALIZED.store(true, Ordering::SeqCst);
        return Ok(());
    };
    let parser = crate::native_key_value_list_parser::Utf8Parser::new(b',');
    if let Err(original) = parser.set_string(Some(flags)) {
        if !native_throwable_sdk::has_catch_membership(&original,
            native_throwable_sdk::CatchMembership::IllegalArgument) {
            return Err(error::Error::Original(original));
        }
        let Some(readout) = native_throwable_sdk::borrowed_readout(&original) else {
            return Err(error::Error::Original(original));
        };
        let tag: Vec<u16> = "SQLiteCompatibilityWalFlags".to_utf16_vec();
        let message: Vec<u16> = format!("Setting has invalid format: {flags}").to_utf16_vec();
        // Keep the caught original IAE alive throughout Log.e; logging failure escapes before
        // sInitialized is set, just as in the original catch body.
        unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 6,
            &tag, &message, readout) }.map_err(|result| error::Error::Original(
                crate::native_log_output::LogPrintFailure::into_callback_failure(result)))?;
        COMPAT_INITIALIZED.store(true, Ordering::SeqCst);
        return Ok(());
    }
    LEGACY_COMPATIBILITY_WAL_ENABLED.store(
        parser.get_boolean("legacy_compatibility_wal_enabled", false)
            .map_err(error::Error::Original)?, Ordering::SeqCst);
    // Java evaluates the default argument even with a wal_syncmode key. Failure here must
    // retain the preceding legacy assignment and leave the other fields/initialized untouched.
    let default = global::wal_sync_mode()?;
    let sync = parser.get_string("wal_syncmode", &default)
        .map_err(error::Error::Original)?.into_owned();
    *COMPAT_WAL_SYNC_MODE.write().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(sync);
    COMPAT_TRUNCATE_SIZE.store(i64::from(parser.get_int("truncate_size", -1).map_err(error::Error::Original)?), Ordering::SeqCst);
    let legacy = LEGACY_COMPATIBILITY_WAL_ENABLED.load(Ordering::SeqCst);
    let sync = COMPAT_WAL_SYNC_MODE.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    crate::native_log_output::info(crate::native_log_output::MAIN, "SQLiteCompatibilityWalFlags",
        &format!("Read compatibility WAL flags: legacy_compatibility_wal_enabled={legacy}, wal_syncmode={}",
            sync.as_deref().unwrap_or("null")));
    COMPAT_INITIALIZED.store(true, Ordering::SeqCst);
    Ok(())
}

extern "C" {
    fn native_sqlite_global_initialize();
}
/// Original native registration before the first database operation in this process.
pub fn initialize_native_runtime() {
    unsafe { native_sqlite_global_initialize() };
}

/// Original nullable SQLiteGlobal.sDefaultSyncMode assignment.
pub fn set_default_sync_mode(value: Option<&str>) {
    let value = value.map(str::to_owned);
    *DEFAULT_SYNC_MODE.write().unwrap_or_else(std::sync::PoisonError::into_inner) = value;
}

/// SQLiteCompatibilityWalFlags.init(null/empty) sets sInitialized and retains the other fields.
pub fn compatibility_wal_init_empty() {
    COMPAT_INITIALIZED.store(true, Ordering::SeqCst);
}
