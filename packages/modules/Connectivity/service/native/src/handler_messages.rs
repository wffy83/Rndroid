// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ConnectivityService-owner Handler.post and Message.sendToTarget sites. A false
//! enqueue result is ignored at these sites; HandlerExecutor's rejection is not substituted.

use native_handler_runtime::{
    CallbackFailure, Handler, HandlerError, MessageOptions, TypedEventDispatcher,
};
use std::sync::Arc;

type Task = Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>;

struct Dispatch;
impl TypedEventDispatcher<Task> for Dispatch {
    fn dispatch(&self, task: Task) {
        if let Err(error) = task() {
            native_log_output::error(
                native_log_output::MAIN,
                "ConnectivityService",
                &format!("Handler callback failed: {error}"),
            );
        }
    }

    fn try_dispatch(&self, task: Task) -> Result<(), CallbackFailure> {
        task()
    }
}

/// Original Handler.post(Runnable), retaining the same Handler object and Looper queue.
pub fn post(
    handler: &Handler,
    task: impl FnOnce() -> Result<(), CallbackFailure> + Send + 'static,
) -> Result<(), HandlerError> {
    send(handler, 0, task)
}

/// Original obtainMessage(what).sendToTarget, with its actual `what` cancellation identity.
pub fn send(
    handler: &Handler,
    what: i32,
    task: impl FnOnce() -> Result<(), CallbackFailure> + Send + 'static,
) -> Result<(), HandlerError> {
    let dispatcher: Arc<dyn TypedEventDispatcher<Task>> = Arc::new(Dispatch);
    let typed = handler.typed(dispatcher);
    match typed.send(
        Box::new(task),
        MessageOptions {
            what,
            ..MessageOptions::default()
        },
    ) {
        Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
        Err(error) => Err(error),
    }
}
