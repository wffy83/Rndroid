// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SQLiteDatabase's selected transaction/listener API projections; Session owns the stack.
use super::{database::{Database, flags}, database_abi::TransactionListener, error::Error};
use std::{ffi::c_void, sync::Arc};

pub(super) fn sleep_after_yield(delay_ms: i64) -> Result<(), Error> {
    match native_thread_client::sleep(delay_ms, 0) {
        Ok(()) | Err(native_thread_client::SleepError::Interrupted) => Ok(()),
        // The caller only invokes sleep for strictly positive millis and nanos=0.
        Err(other) => Err(Error::Other(format!("Thread.sleep invalid positive yield delay: {other:?}"))),
    }
}
impl Database {
    fn begin_with_listener(self: &Arc<Self>, exclusive: bool, listener: Option<TransactionListener>)
        -> Result<(), Error> {
        self.with_reference(|| self.session()?.begin_with_listener(flags(false), exclusive, listener))
    }
    fn locked_by_current_thread(self: &Arc<Self>) -> Result<bool, Error> {
        self.with_reference(|| Ok(self.session()?.has_connection()))
    }
    fn yield_safely(self: &Arc<Self>, delay_ms: i64) -> Result<bool, Error> {
        self.with_reference(|| self.session()?.yield_safely(delay_ms))
    }
}
/// Original beginTransactionWithListener/NonExclusive on the caller's same Session.
/// # Safety
/// Database is a live owner-issued handle. Optional listener/source is borrowed for the
/// call and retained through transaction/callback/failure/final release. Error is writable.
// API: M:android.database.sqlite.SQLiteDatabase#beginTransactionWithListener(android.database.sqlite.SQLiteTransactionListener), M:android.database.sqlite.SQLiteDatabase#beginTransactionWithListenerNonExclusive(android.database.sqlite.SQLiteTransactionListener), M:android.database.sqlite.SQLiteDatabase#beginTransactionNonExclusive()
#[no_mangle]
pub unsafe extern "C" fn native_sqlite_database_begin_transaction_listener(raw: *const c_void,
    exclusive: bool, listener: *const TransactionListener, error: *mut *mut c_void) -> bool {
    Arc::increment_strong_count(raw.cast::<Database>());
    let database = Arc::from_raw(raw.cast::<Database>());
    match database.begin_with_listener(exclusive, listener.as_ref().cloned()) {
        Ok(()) => true, Err(original) => { error.write(original.into_handle()); false },
    }
}
/// Original isDbLockedByCurrentThread, not a process-wide acquired-connection test.
/// # Safety
/// Database is its live handle, output and error are writable until return.
// API: M:android.database.sqlite.SQLiteDatabase#isDbLockedByCurrentThread()
#[no_mangle]
pub unsafe extern "C" fn native_sqlite_database_is_locked_by_current_thread(raw: *const c_void,
    output: *mut bool, error: *mut *mut c_void) -> bool {
    Arc::increment_strong_count(raw.cast::<Database>());
    let database = Arc::from_raw(raw.cast::<Database>());
    match database.locked_by_current_thread() {
        Ok(value) => { output.write(value); true }, Err(original) => { error.write(original.into_handle()); false },
    }
}
/// Original yieldIfContendedSafely(long): same pool priority, listener, release and restart.
/// # Safety
/// Database and output/error live through this synchronous owning-thread transaction call.
// API: M:android.database.sqlite.SQLiteDatabase#yieldIfContendedSafely(long)
#[no_mangle]
pub unsafe extern "C" fn native_sqlite_database_yield_safely(raw: *const c_void, delay_ms: i64,
    output: *mut bool, error: *mut *mut c_void) -> bool {
    Arc::increment_strong_count(raw.cast::<Database>());
    let database = Arc::from_raw(raw.cast::<Database>());
    match database.yield_safely(delay_ms) {
        Ok(value) => { output.write(value); true }, Err(original) => { error.write(original.into_handle()); false },
    }
}
