// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SQLiteDatabase pool identity and its per-thread sessions. No APP-local database/session cache.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::error::Error;
use super::{connection::OpenConfiguration, pool::Pool, session::Session};
use native_monitor_client::Monitor;
use std::{cell::{Cell, RefCell}, rc::Rc, sync::{Arc, Weak}};

pub(super) fn file_error(error: impl Into<native_file_path_client::OperationError>) -> Error {
    match error.into().into_uncaught() {
        Ok(original) => Error::Original(unsafe { native_handler_runtime::CallbackFailure::from_uncaught(original) }),
        Err(original) => Error::Original(native_handler_runtime::CallbackFailure::new(original)),
    }
}

// Original SQLiteDatabase.deleteDatabase(File), including non-short-circuit auxiliary deletes.
// File/UnixFileSystem retain path policy, normalization, actual errno/false and list semantics.
pub(super) fn delete_database(file: &native_file_path_client::FilePath) -> Result<bool, Error> {
    use native_file_path_client::FilePath;
    let mut deleted = file.delete().map_err(file_error)?;
    for suffix in ["-journal", "-shm", "-wal"] {
        let mut path = file.as_utf16().to_vec();
        path.extend(suffix.encode_utf16());
        let auxiliary = FilePath::new(Some(&path)).map_err(file_error)?;
        deleted |= auxiliary.delete().map_err(file_error)?;
    }
    let mut check = file.as_utf16().to_vec();
    check.extend("-wipecheck".encode_utf16());
    let _ = FilePath::new(Some(&check)).map_err(file_error)?.delete().map_err(file_error)?;
    if let Some(directory) = file.parent_file().map_err(file_error)? {
        let mut prefix = file.name().to_vec();
        prefix.extend("-mj".encode_utf16());
        if let Some(files) = directory.list_files().map_err(file_error)? {
            for journal in files {
                if journal.name().starts_with(&prefix) {
                    deleted |= journal.delete().map_err(file_error)?;
                }
            }
        }
    }
    Ok(deleted)
}

pub(super) struct Database {
    references_lock: Monitor,
    references: Cell<i32>,
    lock: Monitor,
    pool: RefCell<Option<Arc<Pool>>>,
    pub path: Vec<u16>,
    configuration: RefCell<OpenConfiguration>,
}
// Original SQLiteClosable object monitor protects references; mLock separately protects pool.
unsafe impl Send for Database {}
unsafe impl Sync for Database {}
// Replaces this database's Java ThreadLocal storage mechanism, not Android thread identity.
// Weak keys do not retain closed database objects; values are released on native thread exit.
thread_local! {
    static SESSIONS: RefCell<Vec<(Weak<Database>, Rc<Session>)>> = const { RefCell::new(Vec::new()) };
}
impl Database {
    pub(super) fn open(path: &[u16], wal: i32, idle_ms: i64, readonly: bool) -> Result<Arc<Self>, Error> {
        Self::open_with_flags(path, wal, idle_ms, readonly, 0)
    }
    pub(super) fn open_with_flags(path: &[u16], wal: i32, idle_ms: i64, readonly: bool,
        open_flags: i32) -> Result<Arc<Self>, Error> {
        super::global::debug_close_idle_connections()?;
        let configuration = OpenConfiguration::new_mode_with_flags(path, wal, readonly, open_flags)?;
        let pool = Pool::open_with_configuration(configuration.clone(), idle_ms)?;
        Ok(Arc::new(Self { references_lock: Monitor::new(), references: Cell::new(1),
            lock: Monitor::new(), pool: RefCell::new(Some(pool)),
            path: path.to_vec(), configuration: RefCell::new(configuration) }))
    }
    pub(super) fn is_readonly(&self) -> bool {
        let _guard = self.lock.enter();
        self.configuration.borrow().readonly
    }
    pub(super) fn path(&self) -> Result<Vec<u16>, Error> {
        let copied = {
            let _guard = self.lock.enter();
            let configuration = self.configuration.borrow();
            let mut path = Vec::new();
            path.try_reserve_exact(configuration.path.len()).map(|()| {
                path.extend_from_slice(&configuration.path);
                path
            })
        };
        // Neither the RefCell borrow nor mLock spans the original error constructor.
        copied.map_err(|_| Error::Original(native_throwable_sdk::out_of_memory_failure()))
    }
    pub(super) fn reopen_readwrite(&self) -> Result<(), Error> {
        let _guard = self.lock.enter();
        let pool = self.pool_for_configuration()?;
        if !self.configuration.borrow().readonly { return Ok(()); }
        let old_flags = {
            let mut configuration = self.configuration.borrow_mut();
            let old_flags = configuration.caller_open_flags;
            configuration.readonly = false;
            configuration.caller_open_flags &= !1;
            old_flags
        };
        let configuration = self.configuration.borrow().clone();
        let result = pool.reconfigure(configuration);
        if result.as_ref().err().map_or(false, Error::is_runtime_exception) {
            let mut configuration = self.configuration.borrow_mut();
            configuration.readonly = true;
            configuration.caller_open_flags = old_flags;
        }
        result
    }
    pub(super) fn with_reference<T>(&self, run: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
        {
            let _guard = self.references_lock.enter();
            if self.references.get() <= 0 {
                let mut message: Vec<_> = "attempt to re-open an already-closed object: SQLiteDatabase: ".to_utf16_vec();
                message.extend_from_slice(&self.path);
                return Err(Error::Original(native_throwable_sdk::illegal_state_message(Some(&message))));
            }
            self.references.set(self.references.get().wrapping_add(1));
        }
        struct Release<'a>(&'a Database);
        impl Drop for Release<'_> { fn drop(&mut self) { self.0.close(); } }
        let _release = Release(self);
        run()
    }
    pub(super) fn is_open(&self) -> bool {
        let _guard = self.lock.enter();
        self.pool.borrow().is_some()
    }
    pub(super) fn version(self: &Arc<Self>) -> Result<i32, Error> {
        // DatabaseUtils.longForQuery -> compileStatement -> SQLiteProgram metadata.
        // PRAGMA is not assumed readonly during prepare; execution uses the actual metadata.
        let sql: Vec<u16> = "PRAGMA user_version;".to_utf16_vec();
        let info = self.with_reference(|| self.session()?.prepare(&sql, flags(false)))?;
        // Statement's no-argument lifetime ends here; the database is not pinned by this read.
        self.session()?.integer(&sql, &[], flags(info.readonly)).map(|value| value as i32)
    }
    pub(super) fn execute_schema(self: &Arc<Self>, sql: &[u16]) -> Result<(), Error> {
        self.with_reference(|| {
            // Schema callbacks also execute their original bootstrap INSERTs. ATTACH
            // and raw transaction statements remain outside this selected overload.
            let ddl = matches!(super::statements::prefix(sql), Some(
                [67, 82, 69] | [68, 82, 79] | [65, 76, 84]));
            let result = (|| {
                // SQLiteProgram trims its statement; executeSql owns the database reference.
                let start = sql.iter().position(|unit| *unit > 0x20).unwrap_or(sql.len());
                let end = sql.iter().rposition(|unit| *unit > 0x20).map_or(start, |i| i + 1);
                let sql = &sql[start..end];
                let info = self.session()?.prepare(sql, flags(false))?;
                self.session()?.execute_schema(sql, flags(info.readonly))
            })();
            // SQLiteDatabase.executeSql finally: close idle non-primary schema readers.
            if ddl {
                let pool = { let _guard = self.lock.enter(); self.pool.borrow().clone() };
                if let Some(pool) = pool { pool.close_available_non_primary(); }
            }
            result
        })
    }
    pub(super) fn begin_exclusive(self: &Arc<Self>) -> Result<(), Error> {
        self.with_reference(|| self.session()?.begin_exclusive(flags(false)))
    }
    pub(super) fn exec_sql(self: &Arc<Self>, sql: &[u16], arguments: &[super::statements::Value<'_>])
        -> Result<(), Error> {
        self.with_reference(|| {
            let kind = super::statements::prefix(sql);
            // This selected existing Provider call family does not publish ATTACH or
            // transaction SQL. Never execute one without its original owner bookkeeping.
            if matches!(kind, Some([65, 84, 84] | [66, 69, 71] | [67, 79, 77] | [69, 78, 68] | [82, 79, 76])) {
                return Err(Error::Other("SQLite ATTACH/raw transaction execSQL is not implemented".to_owned()));
            }
            let result = (|| {
                let start = sql.iter().position(|unit| *unit > 32).unwrap_or(sql.len());
                let end = sql.iter().rposition(|unit| *unit > 32).map_or(start, |index| index + 1);
                let sql = &sql[start..end];
                let info = self.session()?.prepare(sql, flags(false))?;
                if arguments.len() > info.parameters {
                    return Err(Error::Original(native_throwable_sdk::illegal_argument_message(Some(
                        &format!("Too many bind arguments.  {} arguments were provided but the statement needs {} arguments.",
                            arguments.len(), info.parameters).to_utf16_vec()))));
                }
                let mut bindings = vec![super::statements::Value::Null; info.parameters];
                bindings[..arguments.len()].copy_from_slice(arguments);
                self.session()?.changed_rows(sql, &bindings, flags(info.readonly)).map(|_| ())
            })();
            if matches!(kind, Some([67, 82, 69] | [68, 82, 79] | [65, 76, 84])) {
                let pool = { let _guard = self.lock.enter(); self.pool.borrow().clone() };
                if let Some(pool) = pool { pool.close_available_non_primary(); }
            }
            result
        })
    }
    pub(super) fn begin_non_exclusive(self: &Arc<Self>) -> Result<(), Error> {
        self.with_reference(|| self.session()?.begin_non_exclusive(flags(false)))
    }
    pub(super) fn set_locale(&self, locale: native_locale_client::LocaleValue) -> Result<(), Error> {
        let _guard = self.lock.enter();
        let pool = self.pool_for_configuration()?;
        let old = std::mem::replace(&mut self.configuration.borrow_mut().locale, locale);
        let configuration = self.configuration.borrow().clone();
        let result = pool.reconfigure(configuration);
        if result.as_ref().err().map_or(false, Error::is_runtime_exception) {
            // SQLiteDatabase rolls back only its own field. Pool/Connection retain
            // any configuration prefix already committed before the exception.
            self.configuration.borrow_mut().locale = old;
        }
        result
    }
    pub(super) fn is_wal_enabled(&self) -> Result<bool, Error> {
        let _guard = self.lock.enter();
        let _pool = self.pool_for_configuration()?;
        let configuration = self.configuration.borrow().clone();
        Ok(configuration.journal_mode()?.eq_ignore_ascii_case("WAL"))
    }
    pub(super) fn set_wal(&self, enabled: bool) -> Result<bool, Error> {
        let _guard = self.lock.enter();
        let pool = self.pool_for_configuration()?;
        let old = self.configuration.borrow().clone();
        let wal = old.journal_mode()?.eq_ignore_ascii_case("WAL");
        if enabled && wal { return Ok(true); }
        if !enabled && !wal { return Ok(false); }
        if enabled && old.readonly { return Ok(false); }
        if enabled && old.in_memory() {
            log::info!(target: "SQLiteDatabase", "can't enable WAL for memory databases.");
            return Ok(false);
        }
        // Existing ATTACH/raw transaction producers are explicitly unimplemented;
        // this selected setter does not invent an attached-database snapshot.
        {
            let mut configuration = self.configuration.borrow_mut();
            configuration.wal_mode = if enabled { 2 } else { 1 };
            if enabled { configuration.caller_open_flags |= 0x2000_0000; }
            else {
                configuration.caller_open_flags &= !0x2000_0000 & i32::MAX;
                configuration.legacy_wal = false;
            }
        }
        let configuration = self.configuration.borrow().clone();
        let result = pool.reconfigure(configuration);
        if result.as_ref().err().map_or(false, Error::is_runtime_exception) {
            let mut configuration = self.configuration.borrow_mut();
            configuration.wal_mode = old.wal_mode;
            configuration.legacy_wal = old.legacy_wal;
            configuration.caller_open_flags = old.caller_open_flags;
        }
        result.map(|()| enabled)
    }
    fn pool_for_configuration(&self) -> Result<Arc<Pool>, Error> {
        self.pool.borrow().clone().ok_or_else(|| {
            let mut message: Vec<u16> = "The database '".to_utf16_vec();
            message.extend_from_slice(&self.path);
            message.extend("' is not open.".encode_utf16());
            Error::Original(native_throwable_sdk::illegal_state_message(Some(&message)))
        })
    }
    pub(super) fn long_for_query(self: &Arc<Self>, sql: &[u16], arguments: &[Option<&[u16]>])
        -> Result<i64, Error> {
        let statement = self.with_reference(|| super::statement::Statement::compile(self.clone(), sql))?;
        let result = (|| { statement.bind_strings(arguments)?; statement.integer() })();
        statement.close();
        result
    }
    pub(super) fn successful(self: &Arc<Self>) -> Result<(), Error> {
        self.with_reference(|| self.session()?.successful())
    }
    pub(super) fn end(self: &Arc<Self>) -> Result<(), Error> {
        self.with_reference(|| self.session()?.end())
    }
    pub(super) fn session(self: &Arc<Self>) -> Result<Rc<Session>, Error> {
        let key = Arc::downgrade(self);
        if let Some(session) = SESSIONS.with(|values| values.borrow().iter()
            .find(|(owner, _)| Weak::ptr_eq(owner, &key)).map(|(_, value)| value.clone())) {
            return Ok(session);
        }
        let pool = {
            let _guard = self.lock.enter();
            let pool = self.pool.borrow().clone();
            pool.ok_or_else(|| {
                let mut message: Vec<_> = "The database '".to_utf16_vec();
                message.extend_from_slice(&self.path);
                message.extend("' is not open.".encode_utf16());
                Error::Original(native_throwable_sdk::illegal_state_message(Some(&message)))
            })?
        };
        let session = Rc::new(Session::new(pool));
        // Drop expired values outside the map borrow: releasing a pool can call other owners.
        let expired = SESSIONS.with(|values| {
            let old = std::mem::take(&mut *values.borrow_mut());
            let (mut live, dead): (Vec<_>, Vec<_>) = old.into_iter()
                .partition(|(owner, _)| owner.strong_count() != 0);
            live.push((key, session.clone()));
            *values.borrow_mut() = live;
            dead
        });
        drop(expired);
        Ok(session)
    }
    pub(super) fn close(&self) {
        let zero = {
            let _guard = self.references_lock.enter();
            self.references.set(self.references.get().wrapping_sub(1));
            self.references.get() == 0
        };
        if zero { self.dispose(); }
    }
    fn dispose(&self) {
        let pool = {
            let _guard = self.lock.enter();
            self.pool.borrow_mut().take()
        };
        if let Some(pool) = pool { let _ = pool.close(); }
    }
}
impl Drop for Database { fn drop(&mut self) { self.dispose(); } }
pub(super) fn flags(readonly: bool) -> i32 {
    (if readonly { 1 } else { 2 }) |
        if native_handler_runtime::Looper::is_current_main_thread() { 4 } else { 0 }
}
