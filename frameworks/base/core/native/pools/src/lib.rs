// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/Pools.java
//   Copyright (C) 2009 The Android Open Source Project

//! frameworks/base/core/java/android/util/Pools.java.
//! No singleton or shared pool is created here; each original caller owns its
//! actual SimplePool/SynchronizedPool, including its own final backing array.

#[cfg(not(native_framework_libcore))]
extern crate self as native_pools;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex};

/// Original Pool interface. Its required operations retain nullable reference
/// identity, and release can fail before the capacity check.
pub trait Pool<T: ?Sized> {
    /// Removes the most recently pooled nullable object, or returns the empty result.
    fn acquire(&mut self) -> Result<Option<Arc<T>>, CallbackFailure>;
    /// Checks reference identity before capacity and retains an accepted object.
    fn release(&mut self, value: Option<&Arc<T>>) -> Result<bool, CallbackFailure>;
}

/// Original SimplePool, including nullable Object entries and LIFO acquire.
///
/// Holding table: values / members / original pooled objects / acquire removes
/// one slot, or the pool's final drop retires the remaining slots. No outward
/// component root or independently shared singleton is added.
pub struct SimplePool<T: ?Sized> { values: Vec<Option<Arc<T>>>, size: usize }
impl<T: ?Sized> SimplePool<T> {
    /// Original size guard, then final Object[maxPoolSize] allocation.
    pub fn new(max_size: i32) -> Result<Self, CallbackFailure> {
        if max_size <= 0 { return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"The max pool size must be > 0".to_utf16_vec()))); }
        let mut values = Vec::new();
        values.try_reserve_exact(max_size as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        values.resize_with(max_size as usize, || None);
        Ok(Self { values, size: 0 })
    }
    /// Original last occupied slot -> null slot -> decrement size.
    pub fn acquire(&mut self) -> Option<Arc<T>> {
        if self.size == 0 { return None; }
        let index = self.size - 1;
        let value = self.values[index].take();
        self.size -= 1;
        value
    }
    /// Original reference-equality duplicate scan precedes capacity rejection.
    /// A null entry is still an occupied original Object[] slot.
    pub fn release(&mut self, value: Option<&Arc<T>>) -> Result<bool, CallbackFailure> {
        self.release_value(value).map_err(|()| already_in_pool())
    }
    // Pure slot protocol; a synchronized caller ends its storage borrow before
    // constructing the original exception, while keeping the original monitor.
    fn release_value(&mut self, value: Option<&Arc<T>>) -> Result<bool, ()> {
        for resident in &self.values[..self.size] {
            let same = match (resident.as_ref(), value) {
                (None, None) => true,
                (Some(left), Some(right)) => Arc::ptr_eq(left, right),
                _ => false,
            };
            if same { return Err(()); }
        }
        if self.size == self.values.len() { return Ok(false); }
        self.values[self.size] = value.cloned();
        self.size += 1;
        Ok(true)
    }
}

impl<T: ?Sized> Pool<T> for SimplePool<T> {
    fn acquire(&mut self) -> Result<Option<Arc<T>>, CallbackFailure> { Ok(SimplePool::acquire(self)) }
    fn release(&mut self, value: Option<&Arc<T>>) -> Result<bool, CallbackFailure> {
        SimplePool::release(self, value)
    }
}

fn already_in_pool() -> CallbackFailure {
    native_throwable_sdk::illegal_state_message(Some(
        &"Already in the pool!".to_utf16_vec()))
}

/// Original SynchronizedPool: each instance keeps its own slots and the actual
/// supplied monitor. Default construction creates an independent original lock.
/// Holding table: pool / member / original slots / pool drop; lock / member /
/// exact supplied monitor / pool drop. Slot retirees leave the storage lock.
pub struct SynchronizedPool<T: ?Sized> { pool: Mutex<SimplePool<T>>, lock: Option<Arc<Monitor>> }
impl<T: ?Sized> SynchronizedPool<T> {
    /// Original one-argument constructor evaluates new Object before delegating
    /// to the size/lock constructor and its SimplePool super construction.
    pub fn new(max_size: i32) -> Result<Self, CallbackFailure> {
        Self::with_lock(max_size, Arc::new(Monitor::new()))
    }
    /// Original custom-lock constructor. A null lock is accepted by construction;
    /// the subsequent synchronized operation throws NPE after super allocation.
    /// The caller evaluates the lock argument before the size guard/allocation;
    /// a failed super constructor releases this argument without publishing a pool.
    pub fn with_lock(max_size: i32, lock: impl Into<Option<Arc<Monitor>>>) -> Result<Self, CallbackFailure> {
        Ok(Self { pool: Mutex::new(SimplePool::new(max_size)?), lock: lock.into() })
    }
    /// Original monitor encloses the LIFO selection. Only slot mutation holds
    /// the extra storage guard; the returned object is never retired under it.
    pub fn acquire(&self) -> Result<Option<Arc<T>>, CallbackFailure> {
        let lock = self.lock.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let _monitor = lock.enter();
        let value = {
            let mut pool = self.pool.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            pool.acquire()
        };
        Ok(value)
    }
    /// Same monitor encloses the identity scan, capacity check and possible
    /// original exception. Exception construction runs after the storage guard.
    pub fn release(&self, value: Option<&Arc<T>>) -> Result<bool, CallbackFailure> {
        let lock = self.lock.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let _monitor = lock.enter();
        let result = {
            let mut pool = self.pool.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            pool.release_value(value)
        };
        result.map_err(|()| already_in_pool())
    }
}

impl<T: ?Sized> Pool<T> for SynchronizedPool<T> {
    fn acquire(&mut self) -> Result<Option<Arc<T>>, CallbackFailure> { SynchronizedPool::acquire(self) }
    fn release(&mut self, value: Option<&Arc<T>>) -> Result<bool, CallbackFailure> {
        SynchronizedPool::release(self, value)
    }
}
