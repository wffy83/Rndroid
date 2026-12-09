// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original androidx.core.util.Pools.SimplePool: distinct from Framework Pools.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use std::cell::{Cell, RefCell};
pub struct SimplePool<T> { pool: RefCell<Vec<Option<T>>>, size: Cell<usize> }
impl<T> SimplePool<T> {
    pub fn new(maximum: i32) -> Result<Self, CallbackFailure> {
        if maximum <= 0 { return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"The max pool size must be > 0".to_utf16_vec()))); }
        let mut pool = Vec::new();
        pool.try_reserve_exact(maximum as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        pool.resize_with(maximum as usize, || None);
        Ok(Self { pool: RefCell::new(pool), size: Cell::new(0) })
    }
    pub fn acquire(&self) -> Option<T> {
        let size = self.size.get(); if size == 0 { return None; }
        let value = self.pool.borrow_mut()[size - 1].take();
        self.size.set(size - 1); value
    }
    /// Rejects duplicate releases using the caller's original object identity.
    pub fn release(&self, value: &T, same_object: impl Fn(&T, &T) -> bool)
        -> Result<bool, CallbackFailure>
    where T: Clone,
    {
        let size = self.size.get();
        if self.pool.borrow()[..size].iter().flatten().any(|entry| same_object(entry, value)) {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Already in the pool!".to_utf16_vec())));
        }
        if size < self.pool.borrow().len() {
            self.pool.borrow_mut()[size] = Some(value.clone()); self.size.set(size + 1); Ok(true)
        } else { Ok(false) }
    }
}
