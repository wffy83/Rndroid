// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SQLiteTransactionListener SDK object; mutable transaction state stays in shared Session.
use crate::native_sqlite_runtime_client::{Database, DatabaseError};
use native_application_abi::Reference;
use std::{ffi::c_void, sync::Arc};

/// Original SQLiteTransactionListener callbacks, on the thread starting/ending the transaction.
pub trait TransactionCallbacks: Send + Sync + 'static {
    /// Called after BEGIN, before publishing this transaction on the Session stack.
    fn on_begin(&self) -> Result<(), DatabaseError>;
    /// Called before committing, while the same transaction is still the stack top.
    fn on_commit(&self) -> Result<(), DatabaseError>;
    /// Called before rollback; only RuntimeException is caught by the original Session.
    fn on_rollback(&self) -> Result<(), DatabaseError>;
}
/// Same listener allocation, plus an external image lease around its callback/release functions.
#[derive(Clone)]
pub struct TransactionListener(pub(in crate::native_sqlite_runtime_client) crate::native_sqlite_runtime_client::database_abi::TransactionListener);
impl TransactionListener {
    /// Pins the original callback and its actual supplying APP/code root, not a database copy.
    pub fn new<T: TransactionCallbacks>(listener: Arc<T>, source: &Reference) -> Self {
        Self(crate::native_sqlite_runtime_client::database_abi::TransactionListener {
            object: unsafe { Reference::from_raw_parts(Arc::into_raw(listener).cast(), retain::<T>, release::<T>) },
            begin: begin::<T>, commit: commit::<T>, rollback: rollback::<T>, source: source.clone(),
        })
    }
}
// API: M:android.database.sqlite.SQLiteTransactionListener#onBegin()
unsafe extern "C" fn retain<T>(data: *const c_void) { Arc::<T>::increment_strong_count(data.cast()); }
// API: M:android.database.sqlite.SQLiteTransactionListener#onBegin()
unsafe extern "C" fn release<T>(data: *const c_void) { Arc::<T>::decrement_strong_count(data.cast()); }
fn result(value: Result<(), DatabaseError>) -> *mut c_void {
    value.err().map_or(std::ptr::null_mut(), DatabaseError::into_owned)
}
// API: M:android.database.sqlite.SQLiteTransactionListener#onBegin()
unsafe extern "C" fn begin<T: TransactionCallbacks>(data: *const c_void) -> *mut c_void {
    result((*data.cast::<T>()).on_begin())
}
// API: M:android.database.sqlite.SQLiteTransactionListener#onCommit()
unsafe extern "C" fn commit<T: TransactionCallbacks>(data: *const c_void) -> *mut c_void {
    result((*data.cast::<T>()).on_commit())
}
// API: M:android.database.sqlite.SQLiteTransactionListener#onRollback()
unsafe extern "C" fn rollback<T: TransactionCallbacks>(data: *const c_void) -> *mut c_void {
    result((*data.cast::<T>()).on_rollback())
}
impl Database {
    /// Original BEGIN IMMEDIATE without a listener, not APP-generated SQL.
    pub fn begin_transaction_non_exclusive(&self) -> Result<(), DatabaseError> {
        self.begin_with_listener(false, None)
    }
    /// Original nonexclusive transaction with the same listener retained in shared Session.
    pub fn begin_transaction_with_listener_non_exclusive(&self, listener: &TransactionListener)
        -> Result<(), DatabaseError> { self.begin_with_listener(false, Some(listener)) }
    /// Original exclusive transaction with an optional listener.
    pub fn begin_transaction_with_listener(&self, listener: Option<&TransactionListener>)
        -> Result<(), DatabaseError> { self.begin_with_listener(true, listener) }
    fn begin_with_listener(&self, exclusive: bool, listener: Option<&TransactionListener>)
        -> Result<(), DatabaseError> {
        let mut error = std::ptr::null_mut();
        if unsafe { native_sqlite_database_begin_transaction_listener(self.transaction_reference(), exclusive,
            listener.map_or(std::ptr::null(), |listener| &listener.0), &mut error) } { Ok(()) }
        else { Err(unsafe { DatabaseError::from_owned(error) }) }
    }
    /// Same calling-thread Session.hasConnection, with its original database reference scope.
    pub fn is_db_locked_by_current_thread(&self) -> Result<bool, DatabaseError> {
        let (mut result, mut error) = (false, std::ptr::null_mut());
        if unsafe { native_sqlite_database_is_locked_by_current_thread(self.transaction_reference(),
            &mut result, &mut error) } { Ok(result) }
        else { Err(unsafe { DatabaseError::from_owned(error) }) }
    }
    /// Same safe-yield checks and pool waiter priority; no transaction is fabricated.
    pub fn yield_if_contended_safely(&self, delay_ms: i64) -> Result<bool, DatabaseError> {
        let (mut result, mut error) = (false, std::ptr::null_mut());
        if unsafe { native_sqlite_database_yield_safely(self.transaction_reference(), delay_ms,
            &mut result, &mut error) } { Ok(result) }
        else { Err(unsafe { DatabaseError::from_owned(error) }) }
    }
}
extern "C" {
    fn native_sqlite_database_begin_transaction_listener(database: *const c_void, exclusive: bool,
        listener: *const crate::native_sqlite_runtime_client::database_abi::TransactionListener, error: *mut *mut c_void) -> bool;
    fn native_sqlite_database_is_locked_by_current_thread(database: *const c_void,
        output: *mut bool, error: *mut *mut c_void) -> bool;
    fn native_sqlite_database_yield_safely(database: *const c_void, delay_ms: i64,
        output: *mut bool, error: *mut *mut c_void) -> bool;
}
