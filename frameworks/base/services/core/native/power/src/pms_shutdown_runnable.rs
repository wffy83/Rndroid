// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PowerManagerService's API-34 UI Runnable and its Binder-caller wait boundary.
//!
//! The Runnable is a fresh object for each request. Its monitor is distinct from
//! ShutdownThread's process-wide started guard and remains live while a waiting
//! Binder caller holds this local reference.

use native_framework::native_handler_runtime::{
    CallbackFailure, CallbackToken, Handler, HandlerError, MessageOptions, TypedEventDispatcher,
};
use native_monitor_client::{Monitor, WaitError};
use std::sync::{Arc, Mutex, PoisonError};

type ShutdownAction = Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>;

struct ShutdownRunnable {
    monitor: Monitor,
    action: Mutex<Option<ShutdownAction>>,
}

struct ShutdownRunnableDispatcher;

impl TypedEventDispatcher<Arc<ShutdownRunnable>> for ShutdownRunnableDispatcher {
    fn dispatch(&self, _: Arc<ShutdownRunnable>) {
        unreachable!("Power shutdown Runnable uses fallible Handler dispatch")
    }

    fn try_dispatch(&self, runnable: Arc<ShutdownRunnable>) -> Result<(), CallbackFailure> {
        // PMS synchronizes on this exact Runnable while invoking ShutdownThread.
        // Take the action under the Rust field lock, then release that lock before
        // calling any owner that may reenter the Handler or Context.
        let _runnable_guard = runnable.monitor.enter();
        let action = runnable
            .action
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .expect("shutdown Runnable dispatched once");
        action()
    }
}

/// Post PMS's asynchronous Message to its existing UiThread Handler. With
/// `wait=true`, wait forever on the same Runnable monitor, including if the
/// queue rejected the Message or the UI callback returned. Interrupts are
/// consumed and ignored, as in `shutdownOrRebootInternal`.
pub(in crate::native_power) fn dispatch_and_wait(
    ui_handler: &Handler,
    action: impl FnOnce() -> Result<(), CallbackFailure> + Send + 'static,
    wait: bool,
) -> Result<(), CallbackFailure> {
    let runnable = Arc::new(ShutdownRunnable {
        monitor: Monitor::new(),
        action: Mutex::new(Some(Box::new(action))),
    });
    let message = ui_handler.typed(Arc::new(ShutdownRunnableDispatcher));
    let options = MessageOptions {
        asynchronous: true,
        callback_token: Some(CallbackToken::new()),
        ..MessageOptions::default()
    };
    match message.send(Arc::clone(&runnable), options) {
        Ok(()) | Err(HandlerError::QueueClosed) => {}
        Err(HandlerError::CallbackFailed(failure)) => return Err(failure),
        Err(error) => return Err(CallbackFailure::new(error)),
    }

    if wait {
        let runnable_guard = runnable.monitor.enter();
        loop {
            match runnable_guard.wait(0, 0) {
                Ok(()) | Err(WaitError::Interrupted) => {}
                Err(WaitError::InvalidTimeout) => {
                    unreachable!("zero-timeout Runnable monitor wait is valid")
                }
            }
        }
    }
    Ok(())
}
