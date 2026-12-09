// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SQLiteSession query and OpenHelper transaction path, one instance per database/thread.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::error::Error;
use super::{pool::{Pool, Lease}, connection::NativeConnection, statements::StatementInfo, window::Fill, statements::Value};
use std::{cell::{Cell, RefCell}, rc::Rc, sync::Arc};

pub(super) struct Session {
    pool: Arc<Pool>,
    connection: RefCell<Option<Rc<Connection>>>,
    uses: Cell<u32>,
    transactions: RefCell<Vec<Transaction>>,
}
#[derive(Clone)]
struct Transaction {
    successful: bool,
    child_failed: bool,
    exclusive: bool,
    flags: i32,
    listener: Option<super::database_abi::TransactionListener>,
}
struct Connection {
    native: Arc<NativeConnection>,
    flags: i32,
    lease: RefCell<Option<Lease>>,
}
impl Session {
    pub(super) fn new(pool: Arc<Pool>) -> Self {
        Self { pool, connection: RefCell::new(None), uses: Cell::new(0),
            transactions: RefCell::new(Vec::new()) }
    }
    fn acquire(&self, sql: Option<&[u16]>, flags: i32) -> Result<Use<'_>, Error> {
        let existing = self.connection.borrow().clone();
        let lease = match existing {
            Some(lease) => lease,
            None => {
                // No RefCell borrow across pool open/policy callbacks.
                let lease = self.pool.acquire(sql, flags)?;
                let (native, flags) = lease.connection();
                let lease = Rc::new(Connection { native, flags, lease: RefCell::new(Some(lease)) });
                *self.connection.borrow_mut() = Some(lease.clone());
                lease
            }
        };
        self.uses.set(self.uses.get() + 1);
        Ok(Use { session: self, lease: Some(lease) })
    }
    pub(super) fn prepare(&self, sql: &[u16], flags: i32) -> Result<StatementInfo, Error> {
        let used = self.acquire(Some(sql), flags)?;
        let result = used.lease.as_ref().unwrap().native.prepare(sql);
        used.finish()?;
        result
    }
    pub(super) fn integer(&self, sql: &[u16], args: &[Value<'_>], flags: i32) -> Result<i64, Error> {
        let used = self.acquire(Some(sql), flags)?;
        let connection = used.lease.as_ref().unwrap();
        let result = connection.native.integer(sql, args, connection.flags & 1 != 0);
        used.finish()?;
        result
    }
    pub(super) fn inserted_id(&self, sql: &[u16], args: &[Value<'_>], flags: i32) -> Result<i64, Error> {
        let used = self.acquire(Some(sql), flags)?;
        let connection = used.lease.as_ref().unwrap();
        let result = connection.native.inserted_id(sql, args, connection.flags & 1 != 0);
        used.finish()?;
        result
    }
    pub(super) fn changed_rows(&self, sql: &[u16], args: &[Value<'_>], flags: i32) -> Result<i32, Error> {
        let used = self.acquire(Some(sql), flags)?;
        let connection = used.lease.as_ref().unwrap();
        let result = connection.native.changed_rows(sql, args, connection.flags & 1 != 0);
        used.finish()?;
        result
    }
    pub(super) fn fill(&self, sql: &[u16], args: &[Value<'_>], flags: i32,
        fill: Fill<'_>) -> Result<i32, Error> {
        // This entry is called only for SQL produced by SQLiteQueryBuilder's SELECT path.
        // Raw transaction SQL and transaction listeners are not admitted by this API.
        let used = self.acquire(Some(sql), flags)?;
        let connection = used.lease.as_ref().unwrap();
        let result = connection.native.fill_window(sql, args, connection.flags & 1 != 0, fill);
        used.finish()?;
        result
    }
    // Helper callbacks use DDL/PRAGMA and bootstrap DML, without a CancellationSignal.
    // Keep this narrower than the public execute API (ATTACH/raw transaction SQL not admitted).
    pub(super) fn execute_schema(&self, sql: &[u16], flags: i32) -> Result<(), Error> {
        let used = self.acquire(Some(sql), flags)?;
        let connection = used.lease.as_ref().unwrap();
        let result = connection.native.changed_rows(sql, &[], connection.flags & 1 != 0).map(|_| ());
        used.finish()?;
        result
    }
    fn check_not_successful(&self) -> Result<(), Error> {
        if self.transactions.borrow().last().map_or(false, |top| top.successful) {
            return Err(Error::Original(native_throwable_sdk::illegal_state_message(Some(
                &"Cannot perform this operation because the transaction has already been marked successful.  The only thing you can do now is call endTransaction().".to_utf16_vec()))));
        }
        Ok(())
    }
    pub(super) fn begin_exclusive(&self, flags: i32) -> Result<(), Error> {
        self.begin(flags, true, None)
    }
    pub(super) fn begin_non_exclusive(&self, flags: i32) -> Result<(), Error> {
        self.begin(flags, false, None)
    }
    pub(super) fn begin_with_listener(&self, flags: i32, exclusive: bool,
        listener: Option<super::database_abi::TransactionListener>) -> Result<(), Error> {
        self.begin(flags, exclusive, listener)
    }
    fn begin(&self, flags: i32, exclusive: bool,
        listener: Option<super::database_abi::TransactionListener>) -> Result<(), Error> {
        self.check_not_successful()?;
        let mut used = if self.transactions.borrow().is_empty() { Some(self.acquire(None, flags)?) }
            else { None };
        let result = (|| {
        if self.transactions.borrow().is_empty() {
            let used = used.as_ref().expect("outer transaction acquired its connection");
            let connection = used.lease.as_ref().unwrap();
            connection.native.execute(&if exclusive { "BEGIN EXCLUSIVE;" } else { "BEGIN IMMEDIATE;" }.to_utf16_vec(),
                &[], connection.flags & 1 != 0)?;
        }
        if let Some(listener) = &listener {
            if let Err(error) = listener_call(listener, listener.begin) {
                // Only RuntimeException is caught by SQLiteSession's original listener catch.
                if error.is_runtime_exception() && self.transactions.borrow().is_empty() {
                    let connection = self.connection.borrow().clone().expect("transaction connection");
                    connection.native.execute(&"ROLLBACK;".to_utf16_vec(),
                        &[], connection.flags & 1 != 0)?;
                }
                return Err(error);
            }
        }
        self.transactions.borrow_mut().push(Transaction { successful: false, child_failed: false,
            exclusive, flags, listener });
        Ok(())
        })();
        // Original finally releases iff the transaction stack is still empty, even when
        // BEGIN/onBegin failed. No RefCell loan spans the actual subclass callback.
        if !self.transactions.borrow().is_empty() {
            if let Some(used) = &mut used { used.lease.take(); }
        }
        if let Some(used) = used { used.finish()?; }
        result
    }
    pub(super) fn successful(&self) -> Result<(), Error> {
        self.check_transaction()?;
        self.check_not_successful()?;
        self.transactions.borrow_mut().last_mut().unwrap().successful = true;
        Ok(())
    }
    fn check_transaction(&self) -> Result<(), Error> {
        if self.transactions.borrow().is_empty() {
            return Err(Error::Original(native_throwable_sdk::illegal_state_message(Some(
                &"Cannot perform this operation because there is no current transaction.".to_utf16_vec()))));
        }
        Ok(())
    }
    pub(super) fn end(&self) -> Result<(), Error> {
        self.end_unchecked(false)
    }
    fn end_unchecked(&self, yielding: bool) -> Result<(), Error> {
        self.check_transaction()?;
        let top = self.transactions.borrow().last().unwrap().clone();
        let mut successful = (top.successful || yielding) && !top.child_failed;
        let listener_failure = if let Some(listener) = &top.listener {
            let call = if successful { listener.commit } else { listener.rollback };
            match listener_call(listener, call) {
                Ok(()) => None,
                Err(error) if error.is_runtime_exception() => { successful = false; Some(error) },
                Err(error) => return Err(error),
            }
        } else { None };
        let (successful, outermost) = {
            let mut stack = self.transactions.borrow_mut();
            stack.pop().unwrap();
            if let Some(parent) = stack.last_mut() {
                if !successful { parent.child_failed = true; }
            }
            (successful, stack.is_empty())
        };
        if outermost {
            // Release even if COMMIT/ROLLBACK fails, after the original stack has been popped.
            let used = Use { session: self, lease: self.connection.borrow().clone() };
            let connection = used.lease.as_ref().unwrap();
            let sql = if successful { "COMMIT;" } else { "ROLLBACK;" };
            let result = connection.native.execute(&sql.to_utf16_vec(), &[],
                connection.flags & 1 != 0);
            used.finish()?;
            result?;
        }
        match listener_failure { Some(error) => Err(error), None => Ok(()) }
    }
    pub(super) fn has_connection(&self) -> bool { self.connection.borrow().is_some() }
    pub(super) fn yield_safely(&self, delay_ms: i64) -> Result<bool, Error> {
        self.check_transaction()?;
        self.check_not_successful()?;
        if self.transactions.borrow().len() > 1 {
            return Err(Error::Original(native_throwable_sdk::illegal_state_message(Some(
                &"Cannot perform this operation because a nested transaction is in progress."
                    .to_utf16_vec()))));
        }
        let top = self.transactions.borrow().last().unwrap().clone();
        if top.child_failed { return Ok(false); }
        let connection = self.connection.borrow().clone().expect("active transaction connection");
        let should_yield = connection.lease.borrow().as_ref()
            .expect("active acquired connection").should_yield(top.flags)?;
        if !should_yield { return Ok(false); }
        self.end_unchecked(true)?;
        if delay_ms > 0 { super::transaction::sleep_after_yield(delay_ms)?; }
        self.begin(top.flags, top.exclusive, top.listener)?;
        Ok(true)
    }
}
fn listener_call(listener: &super::database_abi::TransactionListener,
    call: unsafe extern "C" fn(*const std::ffi::c_void) -> *mut std::ffi::c_void) -> Result<(), Error> {
    let error = unsafe { call(listener.object.as_ptr()) };
    if error.is_null() { Ok(()) } else {
        let mut original = unsafe { *Box::from_raw(error.cast::<Error>()) };
        original.retain_callback_source(&listener.source);
        Err(original)
    }
}
struct Use<'a> { session: &'a Session, lease: Option<Rc<Connection>> }
impl Use<'_> {
    fn finish(mut self) -> Result<(), Error> { self.release() }
    fn release(&mut self) -> Result<(), Error> {
        let Some(connection) = self.lease.take() else { return Ok(()); };
        let count = self.session.uses.get() - 1;
        self.session.uses.set(count);
        if count == 0 {
            let lease = connection.lease.borrow_mut().take();
            // Match releaseConnection's order: pool release first, mConnection=null in finally.
            // Keep the original connection object alive across owner/waiter callbacks.
            struct Clear<'a>(&'a Session);
            impl Drop for Clear<'_> {
                fn drop(&mut self) { self.0.connection.borrow_mut().take(); }
            }
            let _clear = Clear(self.session);
            if let Some(lease) = lease { lease.release()?; }
        }
        Ok(())
    }
}
impl Drop for Use<'_> {
    fn drop(&mut self) {
        // Android calls use finish above so a release/reconfigure/log error has original
        // finally precedence. This is only the native unwinding safety net.
        let _ = self.release();
    }
}
