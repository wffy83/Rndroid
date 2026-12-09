// Copyright (C) 2017 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original ScreenLifecycle/Lifecycle observer dispatch on SystemUI's main Handler.
use crate::dump_manager::{DumpManager, Dumpable};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, MutexGuard};
use std::sync::atomic::{AtomicI32, Ordering};

pub const SCREEN_OFF: i32 = 0;
pub const SCREEN_TURNING_ON: i32 = 1;
pub const SCREEN_ON: i32 = 2;
pub const SCREEN_TURNING_OFF: i32 = 3;
const TRACE_TAG_APP: u64 = 1 << 12;

pub trait ScreenObserver: Send + Sync {
    fn on_screen_turning_on(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_screen_turned_on(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_screen_turning_off(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_screen_turned_off(&self) -> Result<(), CallbackFailure> { Ok(()) }
}
pub struct ScreenLifecycle {
    screen_state: AtomicI32,
    observers: Mutex<Vec<Arc<dyn ScreenObserver>>>,
}
impl Dumpable for ScreenLifecycle {}
impl ScreenLifecycle {
    pub fn new(dump_manager: &DumpManager) -> Result<Arc<Self>, CallbackFailure> {
        let lifecycle = Arc::new(Self { screen_state: AtomicI32::new(SCREEN_OFF),
            observers: Mutex::new(Vec::new()) });
        dump_manager.register_dumpable("ScreenLifecycle", lifecycle.clone())?;
        Ok(lifecycle)
    }
    pub fn screen_state(&self) -> i32 { self.screen_state.load(Ordering::Relaxed) }
    pub fn add_observer(&self, observer: Arc<dyn ScreenObserver>) {
        lock(&self.observers).push(observer);
    }
    pub fn remove_observer(&self, observer: &Arc<dyn ScreenObserver>) {
        let retired = {
            let mut values = lock(&self.observers);
            // ArrayList.remove removes the first equal actual observer; these observers
            // retain Object identity, independent of a non-unique trait vtable.
            values.iter().position(|value| std::ptr::eq(
                Arc::as_ptr(value) as *const (), Arc::as_ptr(observer) as *const ()))
                .map(|index| values.remove(index))
        };
        drop(retired);
    }
    pub fn dispatch_screen_turning_on(&self) -> Result<(), CallbackFailure> {
        self.set_screen_state(SCREEN_TURNING_ON);
        self.dispatch(|observer| observer.on_screen_turning_on())
    }
    pub fn dispatch_screen_turned_on(&self) -> Result<(), CallbackFailure> {
        self.set_screen_state(SCREEN_ON);
        self.dispatch(|observer| observer.on_screen_turned_on())
    }
    pub fn dispatch_screen_turning_off(&self) -> Result<(), CallbackFailure> {
        self.set_screen_state(SCREEN_TURNING_OFF);
        self.dispatch(|observer| observer.on_screen_turning_off())
    }
    pub fn dispatch_screen_turned_off(&self) -> Result<(), CallbackFailure> {
        self.set_screen_state(SCREEN_OFF);
        self.dispatch(|observer| observer.on_screen_turned_off())
    }
    fn set_screen_state(&self, state: i32) {
        self.screen_state.store(state, Ordering::Relaxed);
        native_trace_client::trace_counter(TRACE_TAG_APP, Some("screenState"), i64::from(state));
    }
    fn dispatch(&self, call: impl Fn(&dyn ScreenObserver) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        // Original Lifecycle is a live index loop, not an observer snapshot:
        // callbacks may remove/add elements and affect the next size/index read.
        let mut index = 0;
        loop {
            let observer = {
                let values = lock(&self.observers);
                if index >= values.len() { break; }
                Arc::clone(&values[index])
            };
            call(&*observer)?;
            index += 1;
        }
        Ok(())
    }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
