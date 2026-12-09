// Copyright (C) 2019 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original SystemUI BootCompleteCacheImpl shared by the same SystemUIApplication/component.
use crate::dump_manager::{DumpManager, Dumpable};
use native_handler_runtime::CallbackFailure;
use parking_lot::ReentrantMutex;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::sync::atomic::{AtomicBool, Ordering};

pub trait BootCompleteListener: Send + Sync {
    fn on_boot_complete(&self) -> Result<(), CallbackFailure>;
}

pub struct BootCompleteCacheImpl {
    boot_complete: AtomicBool,
    listeners_monitor: ReentrantMutex<()>,
    listeners: Mutex<Vec<Weak<dyn BootCompleteListener>>>,
}
impl Dumpable for BootCompleteCacheImpl {}
impl BootCompleteCacheImpl {
    /// The constructor registers THIS same object; it is not a cache-local dump snapshot.
    pub fn new(dump_manager: &DumpManager) -> Result<Arc<Self>, CallbackFailure> {
        let cache = Arc::new(Self { boot_complete: AtomicBool::new(false),
            listeners_monitor: ReentrantMutex::new(()), listeners: Mutex::new(Vec::new()) });
        dump_manager.register_dumpable("BootCompleteCacheImpl", cache.clone())?;
        Ok(cache)
    }
    pub fn is_boot_complete(&self) -> bool { self.boot_complete.load(Ordering::SeqCst) }
    /// Commit the original AtomicBoolean before entering the reentrant listeners monitor.
    /// The callback failure escapes with bootComplete=true and without the normal-only clear.
    pub fn set_boot_complete(&self) -> Result<(), CallbackFailure> {
        if self.boot_complete.compare_exchange(false, true, Ordering::SeqCst,
            Ordering::SeqCst).is_err() { return Ok(()); }
        let _monitor = self.listeners_monitor.lock();
        let mut index = 0;
        loop {
            let listener = {
                let listeners = lock(&self.listeners);
                if index == listeners.len() { break; }
                listeners[index].upgrade()
            };
            if let Some(listener) = listener { listener.on_boot_complete()?; }
            index += 1;
        }
        let retired = std::mem::take(&mut *lock(&self.listeners));
        drop(retired);
        Ok(())
    }
    /// Original two AtomicBoolean reads with the second inside synchronized(listeners).
    pub fn add_listener(&self, listener: &Arc<dyn BootCompleteListener>) -> bool {
        if self.is_boot_complete() { return true; }
        let _monitor = self.listeners_monitor.lock();
        if self.is_boot_complete() { return true; }
        lock(&self.listeners).push(Arc::downgrade(listener));
        false
    }
    pub fn remove_listener(&self, listener: &Arc<dyn BootCompleteListener>) {
        if self.is_boot_complete() { return; }
        let _monitor = self.listeners_monitor.lock();
        let mut retained = Vec::new();
        let mut values = lock(&self.listeners);
        values.retain(|value| match value.upgrade() {
            None => false,
            Some(value) => {
                // These original listeners use Object identity, not non-unique vtable identity.
                let keep = !std::ptr::eq(Arc::as_ptr(&value) as *const (),
                    Arc::as_ptr(listener) as *const ());
                retained.push(value);
                keep
            },
        });
        // Weak-reference checking can temporarily become the last strong root.
        // Drop it only after releasing the extra vector guard, under the same
        // original reentrant monitor rather than during Vec::retain.
        drop(values);
        drop(retained);
    }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
