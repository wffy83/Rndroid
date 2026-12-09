// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original OneHandedTimeoutHandler, its one Runnable and reverse live listener loop.
use crate::handler_executor::{HandlerExecutor, Runnable};
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::{Arc, Mutex, MutexGuard, Weak}};

/// Same original TimeoutListener object.
pub trait TimeoutListener: Send + Sync {
    /// Receives the live timeout value at this original reverse-loop iteration.
    fn on_timeout(&self, seconds: i32) -> Result<(), CallbackFailure>;
}
struct Fields { seconds: i32, millis: i64, listeners: Vec<Option<Arc<dyn TimeoutListener>>> }
/// Same original timeout owner and stable Handler callback identity.
pub struct OneHandedTimeoutHandler {
    executor: Arc<HandlerExecutor>,
    fields: Mutex<Fields>,
    command: Arc<Runnable>,
    source: SourceBinding,
}
struct TimeoutLease { _owner: Arc<OneHandedTimeoutHandler>, _application: SharedReference }
// API: M:java.lang.Runnable#run()
unsafe extern "C" fn retain_timeout(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<TimeoutLease>());
}
// API: M:java.lang.Runnable#run()
unsafe extern "C" fn release_timeout(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<TimeoutLease>()));
}
impl OneHandedTimeoutHandler {
    /// Original initial seconds=8, millis=8000 and empty list; no timer posts here.
    pub fn new(executor: Arc<HandlerExecutor>, source: SourceBinding) -> Arc<Self> {
        Arc::new_cyclic(|same: &Weak<Self>| {
            let invoke = same.clone();
            let escape = same.clone();
            let command = Runnable::new_inward(move || invoke.upgrade()
                .ok_or_else(retired)?.on_stop(), move || {
                let owner = escape.upgrade().ok_or_else(retired)?;
                let application = owner.source.rooted_shared().ok_or_else(retired)?;
                let data = Arc::into_raw(Arc::new(TimeoutLease {
                    _owner: owner, _application: application })).cast();
                Ok(unsafe { SharedReference::from_owned(Reference::from_raw_parts(data, retain_timeout, release_timeout)) })
            });
            Self { executor, fields: Mutex::new(Fields {
                seconds: 8, millis: 8000, listeners: Vec::new() }), command, source }
        })
    }
    /// Original live seconds getter.
    pub fn timeout(&self) -> i32 { lock(&self.fields).seconds }
    /// Commits seconds, derives TimeUnit.SECONDS.toMillis, then resets the same Runnable.
    pub fn set_timeout(&self, seconds: i32) -> Result<(), CallbackFailure> {
        lock(&self.fields).seconds = seconds;
        // All Java int values fit TimeUnit's long multiplication without saturation.
        let millis = i64::from(self.timeout()) * 1000;
        lock(&self.fields).millis = millis;
        self.reset_timer()
    }
    /// Original removal by that one final Runnable's identity.
    pub fn remove_timer(&self) { self.executor.remove_callbacks(&self.command); }
    /// Original remove-before-zero checks and delayed admission of the same command.
    pub fn reset_timer(&self) -> Result<(), CallbackFailure> {
        self.remove_timer();
        if self.timeout() == 0 { return Ok(()); }
        if self.timeout() != 0 {
            let millis = { lock(&self.fields).millis };
            self.executor.execute_delayed(self.command.clone(), millis)?;
        }
        Ok(())
    }
    /// Original add preserves duplicate/null entries.
    pub fn register_timeout_listener(&self, listener: Option<Arc<dyn TimeoutListener>>) {
        lock(&self.fields).listeners.push(listener);
    }
    /// Original Handler.hasCallbacks on the same stable token.
    pub fn has_scheduled_timeout(&self) -> bool { self.executor.has_callback(&self.command) }
    fn on_stop(&self) -> Result<(), CallbackFailure> {
        let mut index = lock(&self.fields).listeners.len() as i64 - 1;
        while index >= 0 {
            let (value, size) = {
                let fields = lock(&self.fields);
                (fields.listeners.get(index as usize).cloned(), fields.listeners.len())
            };
            let value = value.ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(Some(
                &format!("Index {index} out of bounds for length {size}")
                    .encode_utf16().collect::<Vec<_>>())))?;
            // Java evaluates listener before the live mTimeout argument.
            let seconds = self.timeout();
            value.ok_or_else(native_throwable_sdk::null_pointer_failure)?.on_timeout(seconds)?;
            index -= 1;
        }
        Ok(())
    }
}
fn retired() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe,
        "NativeBoundary: original OneHanded timeout enclosing source was retired"))
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

