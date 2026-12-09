// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The SQLiteGlobal getters required by default writable connections, in original call order.
#[cfg(native_framework_libcore)]
use crate::native_statfs;
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
use parking_lot::ReentrantMutex;
use std::cell::Cell;
static DEFAULT_PAGE_SIZE: ReentrantMutex<Cell<i32>> = ReentrantMutex::new(Cell::new(0));
static DEBUG_CLOSE_IDLE: once_cell::sync::OnceCell<Result<bool, native_handler_runtime::CallbackFailure>> = once_cell::sync::OnceCell::new();

// SQLiteDatabase's original class-static property is initialized on first actual database
// construction, never by constructing SQLiteOpenHelper or AndroidX's lazy wrapper.
pub(super) fn debug_close_idle_connections() -> Result<bool, super::error::Error> {
    DEBUG_CLOSE_IDLE.get_or_init(|| native_system_properties::get_boolean(
        "persist.debug.sqlite.close_idle_connections", false)
        .map_err(native_handler_runtime::CallbackFailure::new)).clone()
        .map_err(super::error::Error::Original)
}
pub(super) fn effective_idle_timeout(in_memory: bool, requested: i64) -> Result<i64, super::error::Error> {
    if in_memory { return Ok(i64::MAX); }
    if requested >= 0 { return Ok(requested); }
    if !debug_close_idle_connections()? { return Ok(i64::MAX); }
    // Java evaluates Resources.getSystem().getInteger before passing that fallback to
    // SystemProperties.getInt. Keep the exact original resource/exception at this open site.
    let fallback = native_system_resources_client::Resources::system()
        .integer(ids::DB_DEFAULT_IDLE_CONNECTION_TIMEOUT)
        .map_err(|original| super::error::Error::Original(original.into_callback_failure()))?;
    native_system_properties::get_int("debug.sqlite.idle_connection_timeout", fallback)
        .map(i64::from).map_err(|original| super::error::Error::Original(
            native_handler_runtime::CallbackFailure::new(original)))
}

use super::resource_ids as ids;
use super::error::Error;
fn string(id: u32) -> Result<String, Error> {
    native_system_resources_client::Resources::system().string(id)
        .map_err(|failure| Error::Original(failure.into_callback_failure()))
}
fn integer(id: u32) -> Result<i32, Error> {
    native_system_resources_client::Resources::system().integer(id)
        .map_err(|failure| Error::Original(failure.into_callback_failure()))
}
fn property(key: &str, fallback: String) -> Result<String, Error> {
    let value = native_system_properties::get(key).map_err(|e| e.to_string())?;
    Ok(if value.is_empty() { fallback } else { value })
}
pub(super) fn default_page_size() -> Result<i32, Error> {
    let cached = DEFAULT_PAGE_SIZE.lock();
    if cached.get() == 0 {
        cached.set(native_statfs::block_size(Some(&[47, 100, 97, 116, 97]))
            .map_err(Error::Original)?);
    }
    native_system_properties::get_int("debug.sqlite.pagesize", cached.get())
        .map_err(|error| Error::Original(native_handler_runtime::CallbackFailure::new(error)))
}
pub(super) fn default_journal_mode() -> Result<String, Error> {
    property("debug.sqlite.journalmode", string(ids::DB_DEFAULT_JOURNAL_MODE)?)
}
pub(super) fn default_sync_mode() -> Result<String, Error> {
    let mode = super::DEFAULT_SYNC_MODE.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    if let Some(mode) = mode { return Ok(mode); }
    property("debug.sqlite.syncmode", string(ids::DB_DEFAULT_SYNC_MODE)?)
}
pub(super) fn wal_sync_mode() -> Result<String, Error> {
    let mode = super::DEFAULT_SYNC_MODE.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    if let Some(mode) = mode { return Ok(mode); }
    property("debug.sqlite.wal.syncmode", string(ids::DB_WAL_SYNC_MODE)?)
}
pub(super) fn wal_truncate_size() -> Result<i64, super::error::Error> {
    let setting = super::compatibility_wal_truncate_size()?;
    if setting >= 0 { return Ok(setting); }
    native_system_properties::get_int("debug.sqlite.wal.truncatesize", integer(ids::DB_WAL_TRUNCATE_SIZE)?)
        .map(i64::from).map_err(|e| super::error::Error::from(e.to_string()))
}
pub(super) fn journal_size_limit() -> Result<i32, Error> {
    native_system_properties::get_int("debug.sqlite.journalsizelimit", integer(ids::DB_JOURNAL_SIZE_LIMIT)?)
        .map_err(|e| Error::from(e.to_string()))
}
pub(super) fn wal_auto_checkpoint() -> Result<i32, Error> {
    native_system_properties::get_int("debug.sqlite.wal.autocheckpoint", integer(ids::DB_WAL_AUTOCHECKPOINT)?)
        .map(|value| value.max(1)).map_err(|e| Error::from(e.to_string()))
}
pub(super) fn wal_pool_size() -> Result<usize, Error> {
    native_system_properties::get_int("debug.sqlite.wal.poolsize", integer(ids::DB_CONNECTION_POOL_SIZE)?)
        .map(|value| value.max(2) as usize).map_err(|e| Error::from(e.to_string()))
}
