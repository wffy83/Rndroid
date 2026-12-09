// Copyright (C) 2021 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original OneHandedState class field, reset by every original constructor.
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, MutexGuard, atomic::{AtomicI32, Ordering}};

/// Original STATE_NONE.
pub const STATE_NONE: i32 = 0;
/// Original STATE_ENTERING.
pub const STATE_ENTERING: i32 = 1;
/// Original STATE_ACTIVE.
pub const STATE_ACTIVE: i32 = 2;
/// Original STATE_EXITING.
pub const STATE_EXITING: i32 = 3;
// This is this one original APP class's static field. It is not per Root,
// a Framework state, or an added global manager; unloading its image retires it.
static CURRENT_STATE: AtomicI32 = AtomicI32::new(STATE_NONE);

/// Original OnStateChangedListener default; real Tutorial overrides this body.
pub trait OnStateChangedListener: Send + Sync {
    /// Original empty default implementation.
    fn on_state_changed(&self, _state: i32) -> Result<(), CallbackFailure> { Ok(()) }
}
struct List { values: Vec<Option<Arc<dyn OnStateChangedListener>>>, mod_count: i32 }
/// Same original instance listener list and declaring class's shared state.
pub struct OneHandedState { listeners: Mutex<List> }
impl OneHandedState {
    /// Empty instance list followed by the original constructor's static reset.
    pub fn new() -> Arc<Self> {
        let state = Arc::new(Self { listeners: Mutex::new(List { values: Vec::new(), mod_count: 0 }) });
        CURRENT_STATE.store(STATE_NONE, Ordering::Relaxed);
        state
    }
    /// Original ArrayList.add, including a possible null entry.
    pub fn add_s_listeners(&self, listener: Option<Arc<dyn OnStateChangedListener>>) {
        let mut list = lock(&self.listeners);
        list.values.push(listener);
        list.mod_count = list.mod_count.wrapping_add(1);
    }
    /// Original live shared static value, not an instance snapshot.
    pub fn state(&self) -> i32 { CURRENT_STATE.load(Ordering::Relaxed) }
    /// Original two live static reads and short-circuit predicate.
    pub fn is_transitioning(&self) -> bool {
        CURRENT_STATE.load(Ordering::Relaxed) == STATE_ENTERING
            || CURRENT_STATE.load(Ordering::Relaxed) == STATE_EXITING
    }
    /// Original live static active-state predicate.
    pub fn is_in_one_handed(&self) -> bool { self.state() == STATE_ACTIVE }
    /// Static assignment precedes ArrayList.forEach's fixed-size/modCount loop.
    /// No Rust guard spans an original listener invocation or final release.
    pub fn set_state(&self, state: i32) -> Result<(), CallbackFailure> {
        CURRENT_STATE.store(state, Ordering::Relaxed);
        let (count, expected) = {
            let list = lock(&self.listeners);
            if list.values.is_empty() { return Ok(()); }
            (list.values.len(), list.mod_count)
        };
        for index in 0..count {
            let listener = {
                let list = lock(&self.listeners);
                if list.mod_count != expected { break; }
                list.values[index].clone()
            };
            listener.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .on_state_changed(state)?;
        }
        if lock(&self.listeners).mod_count != expected {
            return Err(native_throwable_sdk::concurrent_modification_failure());
        }
        Ok(())
    }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

