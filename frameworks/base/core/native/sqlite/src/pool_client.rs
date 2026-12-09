// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless ownership adapter for the shared SQLiteConnectionPool C boundary.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_sqlite_runtime_client::WalMode;
use std::{ffi::{c_char, c_void, CStr}, marker::PhantomData, ptr::NonNull, rc::Rc};
extern "C" {
    fn native_framework_sqlite_pool_open(path: *const u16, length: usize, wal: i32,
        idle_ms: i64, error: *mut c_char, capacity: usize) -> *const c_void;
    fn native_framework_sqlite_pool_acquire(pool: *const c_void, flags: i32,
        sql: *const u16, length: usize, error: *mut c_char, capacity: usize) -> *mut c_void;
    fn native_framework_sqlite_pool_release(lease: *mut c_void);
    fn native_framework_sqlite_pool_integer(lease: *mut c_void, sql: *const u16, length: usize,
        args: *const crate::native_sqlite_runtime_client::bind_abi::BindArg, count: usize, value: *mut i64, error: *mut c_char, capacity: usize) -> bool;
    fn native_framework_sqlite_pool_close(pool: *const c_void,
        error: *mut c_char, capacity: usize) -> bool;
    fn native_framework_sqlite_pool_drop(pool: *const c_void);
    fn native_framework_sqlite_pool_fill_window(lease: *mut c_void, sql: *const u16, length: usize,
        args: *const crate::native_sqlite_runtime_client::bind_abi::BindArg, count: usize, window: *mut c_void,
        start: i32, required: i32, count_all: bool, rows: *mut i32,
        error: *mut c_char, capacity: usize) -> bool;
}
fn description(buffer: &[c_char]) -> String {
    unsafe { CStr::from_ptr(buffer.as_ptr()) }.to_string_lossy().into_owned()
}
/// One pool identity in the Framework DSO, not a client-local connection list or monitor.
pub struct ConnectionPool(NonNull<c_void>);
unsafe impl Send for ConnectionPool {}
unsafe impl Sync for ConnectionPool {}
impl ConnectionPool {
    /// Captures database configuration once. MAX disables idle closure; memory DBs never idle-close.
    pub fn open(path: &[u16], wal: WalMode, idle_ms: i64) -> Result<Self, String> {
        let mut error = [0; 1024];
        let raw = unsafe { native_framework_sqlite_pool_open(path.as_ptr(), path.len(), wal as i32,
            idle_ms, error.as_mut_ptr(), error.len()) };
        NonNull::new(raw.cast_mut()).map(Self).ok_or_else(|| description(&error))
    }
    /// Original SQL-aware acquisition without a CancellationSignal. Flag bits: read-only=1,
    /// primary affinity=2, interactive=4. The cache and selection remain in the shared owner.
    pub fn acquire(&self, sql: Option<&[u16]>, flags: i32) -> Result<ConnectionLease, String> {
        let mut error = [0; 1024];
        let (sql, length) = sql.map_or((std::ptr::null(), 0), |s| (s.as_ptr(), s.len()));
        let raw = unsafe { native_framework_sqlite_pool_acquire(self.0.as_ptr(), flags,
            sql, length, error.as_mut_ptr(), error.len()) };
        let owner = LeaseOwner(NonNull::new(raw).ok_or_else(|| description(&error))?);
        Ok(ConnectionLease { owner, _thread: PhantomData })
    }
    /// Rejects future checkout and wakes waiters. Existing leases close when returned.
    pub fn close(&self) -> Result<(), String> {
        let mut error = [0; 1024];
        if unsafe { native_framework_sqlite_pool_close(self.0.as_ptr(), error.as_mut_ptr(), error.len()) } {
            Ok(())
        } else { Err(description(&error)) }
    }
}
impl Drop for ConnectionPool {
    fn drop(&mut self) {
        let _ = self.close();
        unsafe { native_framework_sqlite_pool_drop(self.0.as_ptr()); }
    }
}
struct LeaseOwner(NonNull<c_void>);
impl Drop for LeaseOwner {
    fn drop(&mut self) { unsafe { native_framework_sqlite_pool_release(self.0.as_ptr()); } }
}
/// Exclusive checkout. Statements and engine/cache state never leave the original owner.
pub struct ConnectionLease {
    owner: LeaseOwner,
    _thread: PhantomData<Rc<()>>,
}
impl ConnectionLease {
    /// Original window fill/count, borrowing the window until the shared owner's execution ends.
    pub fn fill_window(&self, sql: &[u16], args: &[crate::native_sqlite_runtime_client::BindValue<'_>],
        window: &mut crate::native_sqlite_runtime_client::CursorWindow, start: i32, required: i32, count_all: bool) -> Result<i32, String> {
        let mut error = [0; 1024];
        let mut rows = 0;
        let args = crate::native_sqlite_runtime_client::bind_client::encode(args);
        if unsafe { native_framework_sqlite_pool_fill_window(self.owner.0.as_ptr(),
            sql.as_ptr(), sql.len(), args.as_ptr(), args.len(), window.raw.as_ptr(),
            start, required, count_all, &mut rows, error.as_mut_ptr(), error.len()) } { Ok(rows) }
        else { Err(description(&error)) }
    }
    /// Original executeForLong with typed bindings and no CancellationSignal.
    pub fn integer(&self, sql: &[u16], args: &[crate::native_sqlite_runtime_client::BindValue<'_>]) -> Result<i64, String> {
        let mut error = [0; 1024];
        let mut value = 0;
        let args = crate::native_sqlite_runtime_client::bind_client::encode(args);
        if !unsafe { native_framework_sqlite_pool_integer(self.owner.0.as_ptr(),
            sql.as_ptr(), sql.len(), args.as_ptr(), args.len(), &mut value, error.as_mut_ptr(), error.len()) } {
            return Err(description(&error));
        }
        Ok(value)
    }
    /// SQLiteDatabase.getVersion, including the shared connection's readonly and disk policies.
    pub fn version(&self) -> Result<i32, String> {
        self.integer(&"PRAGMA user_version".to_utf16_vec(), &[]).map(|v| v as i32)
    }
}
