// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SQLiteConnectionPool allocation/lifetime and SQL-cache selection.
//! Arbitrary reconfiguration, cancellation and full Session execution remain unfinished.
//! Pool state lives only in this Framework DSO; clients receive owned narrow-C leases.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::error::Error;
use super::connection::{NativeConnection, OpenConfiguration, write_error};
use native_handler_runtime::{Looper, MessageOptions, TypedHandler, uptime_millis};
use native_monitor_client::Monitor;
use native_thread_client::Thread;
use std::{cell::{Cell, RefCell}, collections::BTreeMap, ffi::{c_char, c_void}, sync::Arc};

const READ_ONLY: i32 = 1;
const PRIMARY: i32 = 2;
const INTERACTIVE: i32 = 4;
const BUSY_MS: i64 = 30_000;
const CLOSED: &str = "Cannot perform this operation because the connection pool has been closed.";

#[derive(Clone)]
struct Entry { id: i32, primary: bool, connection: Arc<NativeConnection>, configuration: OpenConfiguration }
struct Acquired { primary: bool, discard: bool, reconfigure: bool }
struct Waiter {
    thread: Thread,
    sql: Option<Vec<u16>>,
    flags: i32,
    started: i64,
    result: RefCell<Option<Result<Entry, Error>>>,
}
// Access to results and queue membership is covered by the one Pool monitor.
unsafe impl Send for Waiter {}
unsafe impl Sync for Waiter {}
struct State {
    open: bool,
    next_id: i32,
    primary: Option<Entry>,
    others: Vec<Entry>,
    acquired: BTreeMap<i32, Acquired>,
    waiters: Vec<Arc<Waiter>>,
}
struct Idle { handler: TypedHandler<i32>, timeout: u64 }
pub(super) struct Pool {
    monitor: Monitor,
    state: RefCell<State>,
    configuration: RefCell<OpenConfiguration>,
    max_size: Cell<usize>,
    idle: Option<Idle>,
}
// RefCell borrows never cross owner callbacks, file/SQLite operations or park. All access is
// under the shared recursive monitor, preserving original reentry without aliasing mutable data.
unsafe impl Send for Pool {}
unsafe impl Sync for Pool {}

impl Pool {
    pub(super) fn open(path: &[u16], wal: i32, idle_ms: i64) -> Result<Arc<Self>, Error> {
        Self::open_mode(path, wal, idle_ms, false)
    }
    pub(super) fn open_mode(path: &[u16], wal: i32, idle_ms: i64, readonly: bool) -> Result<Arc<Self>, Error> {
        if idle_ms < -1 { return Err(Error::Invalid("idle timeout must be non-negative or unset".to_owned())); }
        let configuration = OpenConfiguration::new_mode(path, wal, readonly)?;
        Self::open_with_configuration(configuration, idle_ms)
    }
    pub(super) fn open_with_configuration(configuration: OpenConfiguration, idle_ms: i64) -> Result<Arc<Self>, Error> {
        if idle_ms < -1 { return Err(Error::Invalid("idle timeout must be non-negative or unset".to_owned())); }
        let memory = configuration.in_memory();
        let idle_ms = super::global::effective_idle_timeout(memory, idle_ms)?;
        let journal = configuration.journal_mode()?;
        let max_size = if journal.eq_ignore_ascii_case("WAL") { super::global::wal_pool_size()? } else { 1 };
        let handler = if memory || idle_ms == i64::MAX { None } else {
            Some(Looper::main_handler().ok_or("SQLite idle handler requires the original main Looper")?)
        };
        let pool = Arc::new_cyclic(|weak: &std::sync::Weak<Self>| {
            let weak = weak.clone();
            let idle = handler.map(|handler| Idle {
                handler: handler.typed(Arc::new(move |id: i32| {
                    if let Some(pool) = weak.upgrade() { pool.close_idle(id); }
                })),
                // Handler.sendMessageDelayed clamps a negative configured delay to zero.
                timeout: idle_ms.max(0) as u64,
            });
            Self { monitor: Monitor::new(), configuration: RefCell::new(configuration),
                max_size: Cell::new(max_size), idle,
                state: RefCell::new(State { open: false, next_id: 0, primary: None,
                    others: Vec::new(), acquired: BTreeMap::new(), waiters: Vec::new() }) }
        });
        {
            let _guard = pool.monitor.enter();
            let entry = pool.open_connection(true)?;
            pool.released(entry.id);
            let mut state = pool.state.borrow_mut();
            state.primary = Some(entry);
            state.open = true;
        }
        Ok(pool)
    }
    // Atomic lifetime references survive pool transfer and Session.release's finally boundary.
    // The payload remains deliberately !Sync; only the pool's exclusive checkout permits use.
    fn open_connection(&self, primary: bool) -> Result<Entry, Error> {
        let configuration = self.configuration.borrow().clone();
        self.open_configured(&configuration, primary)
    }
    fn open_configured(&self, configuration: &OpenConfiguration, primary: bool) -> Result<Entry, Error> {
        let id = {
            let mut state = self.state.borrow_mut();
            let id = state.next_id;
            state.next_id = id.wrapping_add(1);
            id
        };
        Ok(Entry { id, primary, connection: Arc::new(configuration.open()?), configuration: configuration.clone() })
    }
    fn released(&self, id: i32) {
        if let Some(idle) = &self.idle {
            // sendEmptyMessageDelayed's boolean is ignored by AOSP.
            let _ = idle.handler.send_delayed(id, idle.timeout,
                MessageOptions { what: id, ..MessageOptions::default() });
        }
    }
    fn cancel_idle(&self, id: i32) {
        if let Some(idle) = &self.idle { idle.handler.handler().remove_messages(id); }
    }
    fn close_entry(&self, entry: Entry) {
        let id = entry.id;
        entry.connection.close(); // physical closure is not delayed by a Session object reference
        drop(entry);
        self.cancel_idle(id);
    }
    fn close_idle(&self, id: i32) {
        let _guard = self.monitor.enter();
        let entry = {
            let mut state = self.state.borrow_mut();
            if state.primary.as_ref().map(|e| e.id) == Some(id) { state.primary.take() }
            else { state.others.iter().position(|e| e.id == id).map(|i| state.others.remove(i)) }
        };
        if let Some(entry) = entry { self.close_entry(entry); }
    }
    pub(super) fn close_available_non_primary(&self) {
        let _guard = self.monitor.enter();
        let count = self.state.borrow().others.len();
        for index in 0..count {
            let (id, connection) = {
                let state = self.state.borrow();
                let entry = &state.others[index];
                (entry.id, entry.connection.clone())
            };
            connection.close();
            self.cancel_idle(id);
        }
        self.state.borrow_mut().others.clear();
    }
    fn try_primary(&self) -> Result<Option<Entry>, Error> {
        let available = self.state.borrow_mut().primary.take();
        let entry = if let Some(entry) = available { entry } else {
            if self.state.borrow().acquired.values().any(|entry| entry.primary) { return Ok(None); }
            self.open_connection(true)?
        };
        self.state.borrow_mut().acquired.insert(entry.id, Acquired { primary: true, discard: false, reconfigure: false });
        Ok(Some(entry))
    }
    fn try_non_primary(&self, sql: Option<&[u16]>) -> Result<Option<Entry>, Error> {
        let available = {
            let mut state = self.state.borrow_mut();
            let preferred = if state.others.len() > 1 {
                sql.and_then(|sql| state.others.iter().position(|entry| entry.connection.statement_cached(sql)))
            } else { None };
            if let Some(index) = preferred { Some(state.others.remove(index)) } else { state.others.pop() }
        };
        let entry = if let Some(entry) = available { entry } else {
            let count = {
                let state = self.state.borrow();
                state.acquired.len() + usize::from(state.primary.is_some())
            };
            if count >= self.max_size.get() { return Ok(None); }
            self.open_connection(false)?
        };
        self.state.borrow_mut().acquired.insert(entry.id, Acquired { primary: false, discard: false, reconfigure: false });
        Ok(Some(entry))
    }
    fn try_acquire(&self, sql: Option<&[u16]>, flags: i32) -> Result<Option<Entry>, Error> {
        if flags & PRIMARY == 0 {
            if let Some(entry) = self.try_non_primary(sql)? { return Ok(Some(entry)); }
        }
        self.try_primary()
    }
    fn wake_waiters(&self) {
        let mut index = 0;
        let mut primary_unavailable = false;
        let mut other_unavailable = false;
        loop {
            let waiter = match self.state.borrow().waiters.get(index).cloned() {
                Some(waiter) => waiter, None => break,
            };
            let result = if !self.state.borrow().open { Some(Err(Error::Invalid(CLOSED.to_owned()))) } else {
                let attempt = (|| {
                    if waiter.flags & PRIMARY == 0 && !other_unavailable {
                        if let Some(entry) = self.try_non_primary(waiter.sql.as_deref())? { return Ok(Some(entry)); }
                        other_unavailable = true;
                    }
                    if !primary_unavailable {
                        if let Some(entry) = self.try_primary()? { return Ok(Some(entry)); }
                        primary_unavailable = true;
                    }
                    Ok(None)
                })();
                match attempt { Ok(Some(entry)) => Some(Ok(entry)), Ok(None) => None, Err(e) => Some(Err(e)) }
            };
            if let Some(result) = result {
                self.state.borrow_mut().waiters.remove(index);
                *waiter.result.borrow_mut() = Some(result);
                waiter.thread.unpark();
            } else if primary_unavailable && other_unavailable { break; }
            else { index += 1; }
        }
    }
    pub(super) fn acquire(self: &Arc<Self>, sql: Option<&[u16]>, flags: i32) -> Result<Lease, Error> {
        let waiter;
        {
            let _guard = self.monitor.enter();
            if !self.state.borrow().open { return Err(Error::Invalid(CLOSED.to_owned())); }
            if let Some(entry) = self.try_acquire(sql, flags)? {
                self.cancel_idle(entry.id);
                return Ok(Lease { pool: self.clone(), entry: Some(entry), flags });
            }
            waiter = Arc::new(Waiter { thread: Thread::current(), sql: sql.map(<[u16]>::to_vec), flags,
                started: uptime_millis() as i64, result: RefCell::new(None) });
            let mut state = self.state.borrow_mut();
            let priority = flags & INTERACTIVE;
            let index = state.waiters.iter().position(|w| (w.flags & INTERACTIVE) < priority)
                .unwrap_or(state.waiters.len());
            state.waiters.insert(index, waiter.clone());
        }
        let _registration = Waiting { pool: self.clone(), waiter: waiter.clone() };
        let mut busy_ms = BUSY_MS;
        let mut next_busy = waiter.started.wrapping_add(busy_ms);
        loop {
            native_thread_client::park_nanos(Arc::as_ptr(self) as u64, busy_ms.wrapping_mul(1_000_000));
            native_thread_client::interrupted();
            let _guard = self.monitor.enter();
            if !self.state.borrow().open { return Err(Error::Invalid(CLOSED.to_owned())); }
            let result = waiter.result.borrow_mut().take();
            if let Some(result) = result {
                let entry = result?;
                self.cancel_idle(entry.id);
                return Ok(Lease { pool: self.clone(), entry: Some(entry), flags });
            }
            let now = uptime_millis() as i64;
            if now < next_busy { busy_ms = now.wrapping_sub(next_busy); } else {
                // Operation descriptions require the statement/Session layer, still pending.
                let path = String::from_utf16_lossy(&self.configuration.borrow().path);
                log::warn!(target: "SQLiteConnectionPool", "The connection pool for database '{}' has been unable to grant a connection with flags 0x{flags:x} for {} seconds.",
                    path, (now - waiter.started) as f32 * 0.001);
                busy_ms = BUSY_MS;
                next_busy = now.wrapping_add(busy_ms);
            }
        }
    }
    fn release(&self, mut entry: Entry) -> Result<(), Error> {
        let _guard = self.monitor.enter();
        self.released(entry.id);
        let (acquired, open, excess) = {
            let mut state = self.state.borrow_mut();
            (state.acquired.remove(&entry.id), state.open, state.others.len() >= self.max_size.get())
        };
        let acquired = acquired.expect("connection not acquired from this pool or already released");
        if !open || (!entry.primary && excess) { self.close_entry(entry); return Ok(()); }
        let mut discard = acquired.discard;
        if acquired.reconfigure && !discard {
            let configuration = self.configuration.borrow().clone();
            if let Err(error) = reconfigure_entry(&mut entry, configuration) {
                if !error.is_runtime_exception() { return Err(error); }
                log_reconfigure_failure("released", &entry, error)?;
                discard = true;
            }
        }
        if discard { self.close_entry(entry); }
        else if entry.primary { self.state.borrow_mut().primary = Some(entry); }
        else { self.state.borrow_mut().others.push(entry); }
        self.wake_waiters();
        Ok(())
    }

    // Original reconfigureAllConnectionsLocked: current configuration is read for each call;
    // no state/entry loan spans policy, native collation, SQL, logging or error callbacks.
    fn reconfigure_available(&self) -> Result<(), Error> {
        let ids = {
            let state = self.state.borrow();
            state.primary.iter().chain(state.others.iter()).map(|entry| entry.id).collect::<Vec<_>>()
        };
        for id in ids {
            // The actual available entry remains published while its native configuration
            // runs, as in Java. A local Arc pins that SAME connection, not another checkout.
            let configuration = self.configuration.borrow().clone();
            let snapshot = {
                let mut state = self.state.borrow_mut();
                let entry = if state.primary.as_ref().map(|entry| entry.id) == Some(id) {
                    state.primary.as_mut()
                } else { state.others.iter_mut().find(|entry| entry.id == id) };
                entry.map(|entry| {
                    let old = entry.clone();
                    entry.configuration = configuration.clone();
                    old
                })
            };
            let Some(mut entry) = snapshot else { continue; };
            if let Err(error) = reconfigure_entry(&mut entry, configuration) {
                if !error.is_runtime_exception() { return Err(error); }
                log_reconfigure_failure(if entry.primary { "available primary" }
                    else { "available non-primary" }, &entry, error)?;
                let removed = {
                    let mut state = self.state.borrow_mut();
                    if state.primary.as_ref().map(|entry| entry.id) == Some(id) { state.primary.take() }
                    else { state.others.iter().position(|entry| entry.id == id)
                        .map(|index| state.others.remove(index)) }
                };
                if let Some(entry) = removed { self.close_entry(entry); }
            }
        }
        for acquired in self.state.borrow_mut().acquired.values_mut() {
            if !acquired.discard { acquired.reconfigure = true; }
        }
        Ok(())
    }
    pub(super) fn reconfigure(&self, configuration: OpenConfiguration) -> Result<(), Error> {
        let _guard = self.monitor.enter();
        if !self.state.borrow().open { return Err(closed_error()); }
        let old = self.configuration.borrow().clone();
        let old_wal = old.journal_mode()?.eq_ignore_ascii_case("WAL");
        let new_wal = configuration.journal_mode()?.eq_ignore_ascii_case("WAL");
        let changed = old_wal != new_wal;
        if changed {
            if !self.state.borrow().acquired.is_empty() {
                return Err(Error::Original(native_throwable_sdk::illegal_state_message(Some(
                    &"Write Ahead Logging (WAL) mode cannot be enabled or disabled while there are transactions in progress.  Finish all transactions and release all active database connections first."
                        .to_utf16_vec()))));
            }
            self.close_available_non_primary();
        }
        let changed_flags = old.open_flags() ^ configuration.open_flags();
        let only_compat_changed = changed_flags == i32::MIN;
        if changed_flags != 0 && !only_compat_changed {
            if changed { self.close_available(); }
            let primary = self.open_configured(&configuration, true)?;
            self.close_available();
            for acquired in self.state.borrow_mut().acquired.values_mut() { acquired.discard = true; }
            self.state.borrow_mut().primary = Some(primary);
            *self.configuration.borrow_mut() = configuration;
            self.max_size.set(if new_wal { super::global::wal_pool_size()? } else { 1 });
        } else {
            *self.configuration.borrow_mut() = configuration;
            self.max_size.set(if new_wal { super::global::wal_pool_size()? } else { 1 });
            // Original closeExcessConnections removes the last available non-primary
            // connections before reconfiguring the survivors.
            let limit = self.max_size.get().saturating_sub(1);
            loop {
                let excess = {
                    let mut state = self.state.borrow_mut();
                    if state.others.len() > limit { state.others.pop() } else { None }
                };
                match excess { Some(entry) => self.close_entry(entry), None => break }
            }
            self.reconfigure_available()?;
        }
        self.wake_waiters();
        Ok(())
    }
    fn close_available(&self) {
        self.close_available_non_primary();
        let primary = self.state.borrow().primary.as_ref().map(|e| (e.id, e.connection.clone()));
        if let Some((id, connection)) = primary {
            connection.close();
            self.cancel_idle(id);
            self.state.borrow_mut().primary.take();
        }
    }
    pub(super) fn close(&self) -> Result<(), Error> {
        let _guard = self.monitor.enter();
        let entries = {
            let mut state = self.state.borrow_mut();
            if !state.open { return Err(Error::Invalid(CLOSED.to_owned())); }
            state.open = false;
            let mut entries = std::mem::take(&mut state.others);
            entries.extend(state.primary.take());
            entries
        };
        for entry in entries { self.close_entry(entry); }
        let pending = self.state.borrow().acquired.len();
        if pending != 0 {
            let path = String::from_utf16_lossy(&self.configuration.borrow().path);
            log::info!(target: "SQLiteConnectionPool",
                "The connection pool for {} has been closed but there are still {pending} connections in use. They will be closed as they are released back to the pool.",
                path);
        }
        self.wake_waiters();
        Ok(())
    }
}
pub(super) struct Lease { pool: Arc<Pool>, entry: Option<Entry>, flags: i32 }
impl Lease {
    pub(super) fn release(mut self) -> Result<(), Error> {
        match self.entry.take() { Some(entry) => self.pool.release(entry), None => Ok(()) }
    }
    pub(super) fn connection(&self) -> (Arc<NativeConnection>, i32) {
        (self.entry.as_ref().unwrap().connection.clone(), self.flags)
    }
    pub(super) fn should_yield(&self, flags: i32) -> Result<bool, Error> {
        let _guard = self.pool.monitor.enter();
        let entry = self.entry.as_ref().expect("live acquired SQLite connection");
        let state = self.pool.state.borrow();
        if !state.acquired.contains_key(&entry.id) {
            return Err(Error::Original(native_throwable_sdk::illegal_state_message(Some(
                &"Cannot perform this operation because the specified connection was not acquired from this pool or has already been released."
                    .to_utf16_vec()))));
        }
        if !state.open { return Ok(false); }
        let priority = flags & INTERACTIVE;
        for waiter in &state.waiters {
            if waiter.flags & INTERACTIVE < priority { break; }
            if entry.primary || waiter.flags & PRIMARY == 0 { return Ok(true); }
        }
        Ok(false)
    }
}
impl Drop for Lease {
    fn drop(&mut self) { if let Some(entry) = self.entry.take() { let _ = self.pool.release(entry); } }
}
struct Waiting { pool: Arc<Pool>, waiter: Arc<Waiter> }
impl Drop for Waiting {
    fn drop(&mut self) {
        let _guard = self.pool.monitor.enter();
        self.pool.state.borrow_mut().waiters.retain(|w| !Arc::ptr_eq(w, &self.waiter));
        // A close can win after assignment but before checkout. Release that reservation too.
        let assigned = self.waiter.result.borrow_mut().take();
        if let Some(Ok(entry)) = assigned { let _ = self.pool.release(entry); }
        else { self.pool.wake_waiters(); }
    }
}

fn closed_error() -> Error {
    Error::Original(native_throwable_sdk::illegal_state_message(Some(
        &CLOSED.to_utf16_vec())))
}
fn reconfigure_entry(entry: &mut Entry, configuration: OpenConfiguration) -> Result<(), Error> {
    let changed = entry.configuration.locale != configuration.locale;
    // SQLiteConnection updates its configuration before touching native collators/metadata.
    entry.configuration = configuration;
    if changed && !entry.configuration.no_localized_collators() {
        super::connection::set_locale_from_configuration(&entry.connection,
            &entry.configuration.path, entry.configuration.readonly, &entry.configuration.locale)?;
    }
    Ok(())
}
fn log_reconfigure_failure(kind: &str, entry: &Entry, error: Error) -> Result<(), Error> {
    let message = format!("Failed to reconfigure {kind} connection, closing it: SQLiteConnection: {} ({})",
        String::from_utf16_lossy(&entry.configuration.path), entry.id);
    #[cfg(target_os = "android")]
    {
        let original = error.into_cursor_failure().original;
        let readout = native_throwable_sdk::borrowed_readout(&original)
            .ok_or_else(|| Error::Original(original.clone()))?;
        unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 6,
            &"SQLiteConnectionPool".to_utf16_vec(),
            &message.to_utf16_vec(), readout) }
            .map(|_| ()).map_err(|error| Error::Original(
                crate::native_log_output::LogPrintFailure::into_callback_failure(error)))
    }
    #[cfg(not(target_os = "android"))]
    { log::error!(target: "SQLiteConnectionPool", "{message}: {error}"); Ok(()) }
}

/// # Safety
/// Borrowed UTF-16 path and valid error buffer; returns one owned pool reference.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_pool_open(path: *const u16, length: usize,
    wal: i32, idle_ms: i64, error: *mut c_char, capacity: usize) -> *const c_void {
    if path.is_null() { write_error(error, capacity, "null SQLite path"); return std::ptr::null(); }
    match Pool::open(std::slice::from_raw_parts(path, length), wal, idle_ms) {
        Ok(pool) => Arc::into_raw(pool).cast(),
        Err(e) => { write_error(error, capacity, &e); std::ptr::null() }
    }
}
/// # Safety
/// Live pool reference and optional borrowed UTF-16 SQL; null-CancellationSignal only.
/// Success transfers an exclusive lease. No raw database escapes to the client.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_pool_acquire(raw: *const c_void, flags: i32,
    sql: *const u16, length: usize, error: *mut c_char, capacity: usize) -> *mut c_void {
    Arc::increment_strong_count(raw.cast::<Pool>());
    let pool = Arc::from_raw(raw.cast::<Pool>());
    let sql = if sql.is_null() { None } else { Some(std::slice::from_raw_parts(sql, length)) };
    match pool.acquire(sql, flags) {
        Ok(lease) => Box::into_raw(Box::new(lease)).cast(),
        Err(e) => { write_error(error, capacity, &e); std::ptr::null_mut() }
    }
}
/// # Safety
/// Unique lease after all borrowed views/statements have been destroyed.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_pool_release(raw: *mut c_void) {
    drop(Box::from_raw(raw.cast::<Lease>()));
}
/// # Safety
/// Live lease, borrowed non-null UTF-16 SQL and valid result/error storage.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_pool_integer(raw: *mut c_void,
    sql: *const u16, length: usize, args: *const super::bind_abi::BindArg, count: usize,
    value: *mut i64, error: *mut c_char, capacity: usize) -> bool {
    let lease = &*raw.cast::<Lease>();
    let result = super::statements::decode(args, count).and_then(|args| {
        lease.entry.as_ref().unwrap().connection.integer(
            std::slice::from_raw_parts(sql, length), &args, lease.flags & READ_ONLY != 0)
    });
    match result { Ok(result) => { *value = result; true }, Err(e) => { write_error(error, capacity, &e); false } }
}
/// # Safety
/// Live exclusive lease, uniquely borrowed window, UTF-16 SQL/bind payloads and output storage.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_pool_fill_window(raw: *mut c_void,
    sql: *const u16, length: usize, args: *const super::bind_abi::BindArg, count: usize,
    window: *mut c_void, start: i32, required: i32, count_all: bool,
    rows: *mut i32, error: *mut c_char, capacity: usize) -> bool {
    let lease = &*raw.cast::<Lease>();
    let result = super::statements::decode(args, count).and_then(|args| {
        lease.entry.as_ref().unwrap().connection.fill_window(
            std::slice::from_raw_parts(sql, length), &args, lease.flags & READ_ONLY != 0,
            super::window::Fill { window: &mut *window.cast::<super::window::Window>(),
                start, required, count_all })
    });
    match result { Ok(value) => { *rows = value; true }, Err(e) => { write_error(error, capacity, &e); false } }
}
/// # Safety
/// Live pool reference; explicit close rejects later acquisitions, not existing leases.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_pool_close(raw: *const c_void,
    error: *mut c_char, capacity: usize) -> bool {
    match (*raw.cast::<Pool>()).close() {
        Ok(()) => true, Err(e) => { write_error(error, capacity, &e); false }
    }
}
/// # Safety
/// Consumes one pool reference. In-use leases retain its state until release.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_pool_drop(raw: *const c_void) {
    drop(Arc::from_raw(raw.cast::<Pool>()));
}
