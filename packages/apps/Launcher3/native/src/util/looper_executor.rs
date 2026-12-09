// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Launcher3's original LooperExecutor; work uses its same Handler/public Message.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::SharedReference;
use native_handler_runtime::{CallbackFailure, CallbackToken, Handler, HandlerThread, Looper, MessageQueue,
    RunnableAction, runnable_abi::SharedRunnable};
use std::sync::Arc;

/// The SAME original Runnable, including when it is posted more than once.
/// CallbackToken comes from Handler's shared issuer once at object creation,
/// never from an APP pointer or an executor-local identity registry.
#[derive(Clone)]
pub struct Runnable(Arc<RunnableObject>);
struct RunnableObject {
    action: Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>,
    token: CallbackToken,
}
impl RunnableAction for RunnableObject {
    fn run(&self) -> Result<(), CallbackFailure> { (self.action)() }
}
impl Runnable {
    pub fn new(action: impl Fn() -> Result<(), CallbackFailure> + Send + Sync + 'static) -> Self {
        Self(Arc::new(RunnableObject { action: Arc::new(action), token: CallbackToken::new() }))
    }
    pub fn run(&self) -> Result<(), CallbackFailure> { (self.0.action)() }
    /// Posts on the target View's original Handler or detached run queue.
    pub(crate) fn post_to_view(&self, view: &native_view_client::View, enclosing: &native_view_client::ViewWeak)
        -> Result<bool, CallbackFailure> {
        view.post_shared_in_source(&self.shared(), enclosing)
    }
    /// HandlerRunnable.cancel removes this SAME Runnable, not a newly allocated
    /// callback identity. Handler owns matching and all removed-Message cleanup.
    pub fn remove_from(&self, handler: &Handler) -> usize {
        handler.remove_callbacks(self.0.token, None)
    }
    /// Original Handler.post on the caller-supplied SAME worker Handler.
    pub fn post_to(&self,handler:&Handler,source:&SharedReference)->Result<(),CallbackFailure>{
        self.try_post_to(handler, source).map(|_| ())
    }
    /// Recents needs Handler's boolean when it has a remote controller to
    /// finish if delivery is refused during Looper shutdown.
    pub(crate) fn try_post_to(&self, handler: &Handler, source: &SharedReference) -> Result<bool, CallbackFailure> {
        handler.post_shared(&self.shared(), source)
    }
    pub fn post_delayed_to(&self, handler: &Handler, source: &SharedReference, delay_ms: i64)
        -> Result<(), CallbackFailure> {
        let _accepted = handler.post_delayed_shared(&self.shared(), delay_ms, source)?;
        Ok(())
    }
    /// Utilities.postAsyncCallback's original same Message/Runnable: obtain
    /// target+callback, setAsynchronous(true), then send on that SAME Handler.
    /// No new queue or callback identity is allocated by this helper.
    pub fn post_async_to(&self,handler:&Handler,source:&SharedReference)->Result<(),CallbackFailure>{
        let message = native_message_client::Message::obtain_with_shared_runnable(Some(handler), &self.shared(), source)?;
        message.set_asynchronous(true);
        let _accepted=message.send_to_handler(handler)?;Ok(())
    }
    fn shared(&self) -> SharedRunnable<'static> {
        SharedRunnable::new(self.0.clone(), self.0.token, &[])
    }
}

/// One original new Handler(looper), not a second executor or queue authority.
#[derive(Clone)]
pub struct LooperExecutor {
    handler: Handler,
    handler_thread: Option<Arc<HandlerThread>>,
}
impl LooperExecutor {
    pub fn new(looper: &Looper) -> Result<Self, CallbackFailure> { Self::from_queue(&looper.queue()) }
    pub fn from_queue(queue: &MessageQueue) -> Result<Self, CallbackFailure> {
        Ok(Self { handler: Handler::new_on_queue(Some(queue))?, handler_thread: None })
    }
    pub fn from_handler_thread(thread: Arc<HandlerThread>) -> Result<Self, CallbackFailure> {
        let queue = thread.looper_queue().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(Self { handler: Handler::new_on_queue(Some(&queue))?, handler_thread: Some(thread) })
    }
    pub fn handler(&self) -> &Handler { &self.handler }
    pub fn queue(&self) -> MessageQueue { self.handler.queue() }
    pub fn set_thread_priority(&self, priority: i32) -> Result<(), CallbackFailure> {
        let thread = self.handler_thread.as_ref().ok_or_else(||
            native_throwable_sdk::class_cast_message(Some(&
                "java.lang.Thread cannot be cast to android.os.HandlerThread".to_utf16_vec())))?;
        native_process_priority_client::set_thread_priority(thread.thread_id(), priority)
            .map_err(|original| unsafe { CallbackFailure::from_uncaught(original.into_uncaught()) })
    }
    /// Original execute runs inline only on this same Handler's Looper.
    pub fn execute(&self, runnable: Runnable, source: &SharedReference) -> Result<(), CallbackFailure> {
        if self.handler.is_current_thread() { runnable.run() }
        else { runnable.post_to(&self.handler, source) }
    }
    /// AbstractExecutorService.submit(Runnable): create the original shared
    /// FutureTask first, execute that SAME Runnable, then return the Future.
    /// MAIN executes inline; another Looper posts and Future.get really waits.
    pub fn submit(&self,runnable:Runnable,source:&SharedReference)
        ->Result<native_future_task_client::FutureTask,CallbackFailure>{
        let future = native_future_task_client::FutureTask::from_action(move || runnable.run(), source);
        let name = "java.util.concurrent.FutureTask".to_utf16_vec();
        let task = future.runnable(CallbackToken::new(), &name);
        if self.handler.is_current_thread() { task.run()?; }
        else { let _accepted = self.handler.post_shared(&task, source)?; }
        Ok(future)
    }
    /// Original post always queues. Its false return is ignored by LooperExecutor,
    /// but the SAME Message callback/captures survive until recycle or rejection.
    pub fn post(&self, runnable: Runnable, source: &SharedReference) -> Result<(), CallbackFailure> {
        runnable.post_to(&self.handler,source)
    }
}
