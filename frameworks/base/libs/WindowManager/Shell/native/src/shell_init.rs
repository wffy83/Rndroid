// Copyright (C) 2019 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original ShellInit's live ordered callback list and partial-failure state.
//! Logging is supplied by the actual ShellProtoLogImpl class, never a fake
//! disabled group or the different Framework ProtoLogImpl singleton.
use crate::handler_executor::{HandlerExecutor, Runnable};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, MutexGuard};

/// Actual ShellProtoLogImpl's transformed WM_SHELL_INIT call sites. Its owner
/// must implement all three operations; there are no default/no-op log bodies.
pub trait InitLogging: Send + Sync {
    /// Original adding-callback ProtoLog call after list commit.
    fn adding_callback(&self, actual_simple_name: &str) -> Result<(), CallbackFailure>;
    /// Original first init call with the live list's current size.
    fn initializing_components(&self, count: usize) -> Result<(), CallbackFailure>;
    /// Original normal-return elapsed-time log for that callback.
    fn callback_duration(&self, actual_simple_name: &str, millis: i64) -> Result<(), CallbackFailure>;
}
struct Callback { class_name: &'static str, runnable: Arc<Runnable> }
struct Fields { callbacks: Vec<Arc<Callback>>, has_initialized: bool }
/// One actual WM component's ordered initialization callback owner.
pub struct ShellInit {
    _main_executor: Arc<HandlerExecutor>,
    fields: Mutex<Fields>,
    logging: Arc<dyn InitLogging>,
}
impl ShellInit {
    /// Constructs the original empty list and false initialized bit.
    pub fn new(main_executor: Arc<HandlerExecutor>, logging: Arc<dyn InitLogging>) -> Arc<Self> {
        Arc::new(Self { _main_executor: main_executor, fields: Mutex::new(Fields {
            callbacks: Vec::new(), has_initialized: false }), logging })
    }
    /// `actual_simple_name` is supplied by this callback instance's concrete
    /// construction declaration. It is not inferred by splitting a key/DSO name.
    /// Stored inward closures must not strong-capture their own owning graph.
    pub fn add_init_callback(&self, runnable: Arc<Runnable>, actual_simple_name: &'static str)
        -> Result<(), CallbackFailure> {
        if lock(&self.fields).has_initialized {
            if native_build_time::is_debuggable().map_err(CallbackFailure::new)? {
                return Err(native_throwable_sdk::illegal_argument_message(Some(
                    &"Can not add callback after init".encode_utf16().collect::<Vec<_>>())));
            }
            return Ok(());
        }
        // Commit precedes ProtoLog; a logging failure leaves the original
        // appended callback in the list rather than rolling it back.
        lock(&self.fields).callbacks.push(Arc::new(Callback {
            class_name: actual_simple_name, runnable }));
        self.logging.adding_callback(actual_simple_name)
    }
    /// Invoke the live ordered list, preserving partial failure and normal-only clear.
    pub fn init(&self) -> Result<(), CallbackFailure> {
        let count = lock(&self.fields).callbacks.len();
        self.logging.initializing_components(count)?;
        native_surface_control_sdk::set_debug_usage_after_release(true)?;
        let mut index = 0;
        // Original `for (i < mInitCallbacks.size())`, NOT a fixed snapshot:
        // callbacks appended by an earlier callback are evaluated this pass.
        loop {
            let callback = lock(&self.fields).callbacks.get(index).cloned();
            let Some(callback) = callback else { break; };
            let before = native_system_clock_client::uptime_millis();
            callback.runnable.run()?;
            let after = native_system_clock_client::uptime_millis();
            self.logging.callback_duration(callback.class_name, after.wrapping_sub(before))?;
            index += 1;
        }
        // No finally: any callback/logging failure preserves the live list
        // and false bit. Normal clear releases references outside the Rust
        // borrow, before the original subsequent initialized assignment.
        let retired = std::mem::take(&mut lock(&self.fields).callbacks);
        drop(retired);
        lock(&self.fields).has_initialized = true;
        Ok(())
    }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
