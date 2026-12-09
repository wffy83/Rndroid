// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FrameworkSQLiteOpenHelper constructor / pre-open WAL configuration. The Kotlin
//! lazy delegate is NOT initialized here: no Context.getDatabasePath, SQLite helper or I/O runs.
use native_context_sdk::Context;
use std::sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex};
/// Original SupportSQLiteOpenHelper.Callback root retained by the lazy wrapper.
pub trait Callback: Send + Sync { fn version(&self) -> i32; }
/// The original bundled AndroidX helper; its delegate remains in Framework's SQLite owner.
pub struct FrameworkSQLiteOpenHelper {
    _context: Context,
    _name: String,
    _callback: Arc<dyn Callback>,
    _use_no_backup_directory: bool,
    _allow_data_loss_on_recovery: bool,
    _delegate: Mutex<Option<native_sqlite_runtime_client::OpenHelper>>,
    write_ahead_logging_enabled: AtomicBool,
}
impl FrameworkSQLiteOpenHelper {
    /// FrameworkSQLiteOpenHelperFactory.create with the original default configuration.
    pub fn new(context: Context, name: String, callback: Arc<dyn Callback>) -> Self {
        Self { _context: context, _name: name, _callback: callback,
            _use_no_backup_directory: false, _allow_data_loss_on_recovery: false,
            _delegate: Mutex::new(None), write_ahead_logging_enabled: AtomicBool::new(false) }
    }
    /// Original setWriteAheadLoggingEnabled before delegate initialization only stores its flag.
    /// Opening/read/write and subsequent live-delegate reconfiguration are not supplied here.
    pub fn configure_before_open(&self, enabled: bool) {
        self.write_ahead_logging_enabled.store(enabled, Ordering::Relaxed);
    }
}
