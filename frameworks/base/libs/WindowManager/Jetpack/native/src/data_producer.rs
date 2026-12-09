// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BaseDataProducer's per-object ordered callback monitor.
use native_framework::{native_handler_runtime::CallbackFailure, native_monitor_client::Monitor,
    native_throwable_sdk};
use std::sync::{Arc, Mutex};

pub(crate) type Consumer<T> = dyn Fn(&T) -> Result<(), CallbackFailure> + Send + Sync;
struct State<T> { callbacks: Vec<Arc<Consumer<T>>>, finished: Vec<Arc<Consumer<T>>>, version: u64 }
pub(crate) struct Callbacks<T> { monitor: Monitor, state: Mutex<State<T>> }
impl<T> Callbacks<T> {
    pub(crate) fn new() -> Self {
        Self { monitor: Monitor::new(), state: Mutex::new(State {
            callbacks: Vec::new(), finished: Vec::new(), version: 0 }) }
    }
    // The wrapper's getCurrentData and onListenersChanged run outside this monitor,
    // even when add() observes an already-present Consumer.
    pub(crate) fn add(&self, callback: Arc<Consumer<T>>) {
        let _monitor = self.monitor.enter();
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !state.callbacks.iter().any(|value| same_consumer(value, &callback)) {
            state.callbacks.push(callback);
            state.version = state.version.wrapping_add(1);
        }
    }
    pub(crate) fn remove(&self, callback: &Arc<Consumer<T>>) {
        let _monitor = self.monitor.enter();
        let retired = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.callbacks.iter().position(|value| same_consumer(value, callback)).map(|index| {
                state.version = state.version.wrapping_add(1);
                state.callbacks.remove(index)
            })
        };
        drop(retired);
    }
    pub(crate) fn has_listeners(&self) -> bool {
        let _monitor = self.monitor.enter();
        !self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).callbacks.is_empty()
    }
    pub(crate) fn notify(&self, value: &T) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        // LinkedHashSet's iterator retains its original next chain. No Rust guard
        // spans a Consumer call, but the original reentrant monitor remains held.
        let (callbacks, expected) = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.callbacks.clone(), state.version)
        };
        for callback in callbacks {
            if self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).version != expected {
                return Err(native_throwable_sdk::concurrent_modification_failure());
            }
            callback(value)?;
        }
        // Callback failure skips removeFinishedCallbacksLocked, as in the source.
        let finished = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::take(&mut state.finished)
        };
        for callback in finished { self.remove(&callback); }
        Ok(())
    }
}
fn same_consumer<T>(left: &Arc<Consumer<T>>, right: &Arc<Consumer<T>>) -> bool {
    // Original Object identity is the allocating Consumer, not a Rust trait vtable.
    std::ptr::eq(Arc::as_ptr(left).cast::<()>(), Arc::as_ptr(right).cast::<()>())
}
