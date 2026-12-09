// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original four-entry Pools.SynchronizedPool of the same Frame Transactions.
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use native_surface_control_sdk::Transaction;
use std::sync::{Arc, Mutex};

/// Pool storage belongs to this original Shell object, not the shared Frame owner.
pub struct TransactionPool { pool: Mutex<Vec<Transaction>>, monitor: Monitor }
impl TransactionPool {
    /// Original empty constructor; it allocates no SurfaceControl.Transaction.
    pub fn new() -> Arc<Self> { Arc::new(Self { pool: Mutex::new(Vec::with_capacity(4)), monitor: Monitor::new() }) }
    /// Original last-in-first-out acquire, with new Transaction after leaving the lock.
    pub fn acquire(&self) -> Result<Transaction, CallbackFailure> {
        let value = {
            let _monitor = self.monitor.enter();
            self.pool.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pop()
        };
        match value { Some(value) => Ok(value), None => Transaction::new() }
    }
    /// Original duplicate check precedes capacity. A full pool closes this same
    /// transaction after leaving the pool lock; it does not clear or recycle it.
    pub fn release(&self, transaction: Transaction) -> Result<(), CallbackFailure> {
        {
            let _monitor = self.monitor.enter();
            let mut pool = self.pool.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if pool.iter().any(|value| value.same_object(&transaction)) {
                drop(pool);
                return Err(native_throwable_sdk::illegal_state_message(Some(
                    &"Already in the pool!".encode_utf16().collect::<Vec<_>>())));
            }
            if pool.len() < 4 { pool.push(transaction); return Ok(()); }
        }
        transaction.close()
    }
}
