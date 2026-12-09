// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original viewcapturelib LooperExecutor: one Handler on the supplied Looper,
//! inline only on that SAME Looper. No launcher executor/code is copied here.
use native_application_abi::SharedReference;
use native_handler_runtime::{CallbackFailure, CallbackToken, Handler, HandlerThread, Looper, MessageQueue, RunnableAction, runnable_abi::SharedRunnable};
use std::sync::Arc;

/// One original Runnable and the source of its queued captures.
pub(crate) struct Task {
    action: Box<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>,
    token: CallbackToken,
    // Independent real captures outlive the action's actual foreign retirement.
    _source: SharedReference,
}
impl Task {
    pub(crate) fn new(action: impl Fn() -> Result<(), CallbackFailure> + Send + Sync + 'static,
        source: SharedReference) -> Arc<Self> {
        Arc::new(Self { action: Box::new(action), token: CallbackToken::new(), _source: source })
    }
}
impl RunnableAction for Task {
    fn run(&self) -> Result<(), CallbackFailure> { (self.action)() }
}

#[derive(Clone)]
pub(crate) struct LooperExecutor {
    handler: Handler,
    // HandlerThread drops only its ordinary reference; it never quits here.
    _thread: Option<Arc<HandlerThread>>,
}
impl LooperExecutor {
    pub(crate) fn main() -> Result<Self, CallbackFailure> {
        let queue = Looper::main_queue().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Self::from_queue(&queue)
    }
    fn from_queue(queue: &MessageQueue) -> Result<Self, CallbackFailure> {
        Ok(Self { handler: Handler::new_on_queue(Some(queue))?, _thread: None })
    }
    /// Original new HandlerThread(name,priority), start, then blocking/null
    /// getLooper and new Handler(looper). Failure does not quit a started thread.
    pub(crate) fn create_and_start(name: &str, priority: i32) -> Result<Self, CallbackFailure> {
        let thread = Arc::new(HandlerThread::construct(name, priority)
            .map_err(native_handler_runtime::callback_failure_from_io)?);
        thread.start_constructed().map_err(native_handler_runtime::callback_failure_from_io)?;
        let queue = thread.looper_queue().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let handler = Handler::new_on_queue(Some(&queue))?;
        Ok(Self { handler, _thread: Some(thread) })
    }
    pub(crate) fn execute(&self, task: &Arc<Task>) -> Result<(), CallbackFailure> {
        let runnable = SharedRunnable::new(task.clone(), task.token, &[]);
        self.execute_shared(&runnable, &task._source)
    }

    pub(crate) fn execute_shared(&self, task: &SharedRunnable<'_>, source: &SharedReference)
        -> Result<(), CallbackFailure> {
        if self.handler.is_current_thread() { task.run() }
        else { self.handler.post_shared(task, source).map(|_| ()) }
    }
}
