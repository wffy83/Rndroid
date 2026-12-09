// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original WMShell HandlerExecutor and ShellExecutor blocking calls. This is
//! an APK-local Runnable/executor, not a second Handler, Looper or Thread owner.
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_count_down_latch_client::CountDownLatch;
use native_handler_runtime::{CallbackFailure, CallbackToken, Handler, HandlerError,
    MessageOptions, TypedEventDispatcher};
use std::sync::Arc;

/// Same original Runnable allocation/identity across execute/remove/has calls.
/// Captured inward callbacks use the existing SourceBinding, not an App strong
/// backedge. Each accepted post separately holds the actual App/code lease.
pub struct Runnable {
    token: CallbackToken,
    body: Box<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>,
    // A resident nonstatic Runnable keeps its enclosing edge inward. Handler
    // admission, not this field, acquires the same enclosing object's outward lease.
    root: Option<Box<dyn Fn() -> Result<Option<SharedReference>, CallbackFailure> + Send + Sync>>,
}
impl Runnable {
    /// Original command object, with one stable Handler callback identity.
    pub fn new(body: impl Fn() -> Result<(), CallbackFailure> + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self { token: CallbackToken::new(), body: Box::new(body), root: None })
    }
    /// Same original Runnable identity with an inward enclosing callback and a
    /// separate escaping lease. No second Runnable/token is allocated on posting.
    pub fn new_inward(body: impl Fn() -> Result<(), CallbackFailure> + Send + Sync + 'static,
        root: impl Fn() -> Result<SharedReference, CallbackFailure> + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self { token: CallbackToken::new(), body: Box::new(body),
            root: Some(Box::new(move || root().map(Some))) })
    }
    fn acquire_root(&self) -> Result<Option<SharedReference>, CallbackFailure> {
        match &self.root { Some(root) => root(), None => Ok(None) }
    }
    pub(crate) fn run(&self) -> Result<(), CallbackFailure> { (self.body)() }
}
struct Dispatcher;
struct PostedRunnable { command: Arc<Runnable>, _enclosing: Option<SharedReference> }
impl TypedEventDispatcher<Arc<PostedRunnable>> for Dispatcher {
    fn dispatch(&self, event: Arc<PostedRunnable>) {
        self.try_dispatch(event).expect("original Shell Runnable failure leaves Handler dispatch");
    }
    fn try_dispatch(&self, event: Arc<PostedRunnable>) -> Result<(), CallbackFailure> { event.command.run() }
}

/// The checked await failure is known at the original AQS producer, not by
/// formatting or inspecting a Throwable class name at the Shell catch site.
pub enum BlockingFailure {
    /// Original checked CountDownLatch.await interruption.
    Interrupted(CallbackFailure),
    /// Constructor, queue admission or callback failure outside that catch.
    Original(CallbackFailure),
}
impl From<CallbackFailure> for BlockingFailure {
    fn from(original: CallbackFailure) -> Self { Self::Original(original) }
}

/// Original final mHandler and the same published Application's inward issuer.
/// Field construction never pins Application through Initializer/Shell backedges.
pub struct HandlerExecutor { handler: Handler, source: SourceBinding }
impl native_context_sdk::DeviceStateExecutor for HandlerExecutor {
    fn execute_device_state(&self, task: native_context_sdk::DeviceStateRunnable) -> Result<(), CallbackFailure> {
        // Same executor policy: inline on its Handler thread, otherwise original
        // source-rooted post. No second Runtime HandlerExecutor is substituted.
        let task = Arc::new(task);
        self.execute(Runnable::new(move || task.run()))
    }
}
impl HandlerExecutor {
    /// Wraps the original selected Handler without creating a queue or thread.
    pub fn new(handler: Handler, source: SourceBinding) -> Arc<Self> {
        Arc::new(Self { handler, source })
    }
    /// The thread already selected by this executor for its callbacks.
    pub(crate) fn handler(&self) -> &Handler { &self.handler }

    /// Invoke immediately on that Handler's thread, otherwise post with a pre-acquired root.
    pub fn execute(&self, command: Arc<Runnable>) -> Result<(), CallbackFailure> {
        // Acquire BEFORE immediate invocation or queue admission, not on dequeue.
        let source = self.rooted()?;
        let enclosing = command.acquire_root()?;
        if self.handler.is_current_thread() {
            let _enclosing = enclosing;
            return command.run();
        }
        self.post(command, 0, &source, enclosing)
    }
    /// Original delayed post of the same Runnable and shared cancellation identity.
    pub fn execute_delayed(&self, command: Arc<Runnable>, delay_millis: i64)
        -> Result<(), CallbackFailure> {
        let source = self.rooted()?;
        let enclosing = command.acquire_root()?;
        // Handler.postDelayed clamps a negative delay to zero in the shared owner.
        self.post(command, delay_millis.max(0) as u64, &source, enclosing)
    }
    fn post(&self, command: Arc<Runnable>, delay: u64, source: &Reference, enclosing: Option<SharedReference>)
        -> Result<(), CallbackFailure> {
        let options = MessageOptions { callback_token: Some(command.token), ..MessageOptions::default() };
        match self.handler.typed(Arc::new(Dispatcher))
            // Same Message.callback allocation survives dispatch return until
            // the existing shared payload's final cancellation/recycle release.
            .send_message_delayed_with_source(Arc::new(PostedRunnable { command, _enclosing: enclosing }),
                delay, options, source) {
            Ok(()) => Ok(()),
            Err(error) => self.post_failure(error),
        }
    }
    fn post_failure(&self, error: HandlerError) -> Result<(), CallbackFailure> {
        let original = match error {
            HandlerError::QueueClosed => {
                let mut message = self.handler.object_to_string()?;
                message.extend(" is probably exiting".encode_utf16());
                native_throwable_sdk::runtime_exception_message(Some(&message))
            },
            HandlerError::CallbackFailed(original) => original,
            protocol => CallbackFailure::new(protocol),
        };
        Err(original)
    }
    /// Cancel queued occurrences by the original same Runnable identity.
    pub fn remove_callbacks(&self, command: &Arc<Runnable>) {
        self.handler.remove_callbacks(command.token, None);
    }
    /// Query the original Handler queue for that same Runnable.
    pub fn has_callback(&self, command: &Arc<Runnable>) -> bool {
        self.handler.has_callback(command.token, None)
    }
    /// Original executeBlocking default waits two seconds and IGNORES timeout.
    /// The Runnable counts down only on normal return (not a finally block).
    pub fn execute_blocking(&self, command: Arc<Runnable>) -> Result<(), BlockingFailure> {
        self.execute_blocking_nanos(command, 2_000_000_000)
    }
    /// Original explicit timeout overload; false await result does not cancel the task.
    pub fn execute_blocking_nanos(&self, command: Arc<Runnable>, nanos: i64)
        -> Result<(), BlockingFailure> {
        let latch = Arc::new(CountDownLatch::new(1).map_err(|original| unsafe {
            CallbackFailure::from_uncaught(original)
        })?);
        let completion = latch.clone();
        let original_command = command.clone();
        let wrapper = Arc::new(Runnable { token: CallbackToken::new(), body: Box::new(move || {
            command.run()?;
            completion.count_down();
            Ok(())
        }), root: Some(Box::new(move || original_command.acquire_root())) });
        self.execute(wrapper)?;
        latch.await_nanos_interruptibly(nanos).map(|_| ())
            .map_err(|interrupted| BlockingFailure::Interrupted(unsafe {
                CallbackFailure::from_uncaught(interrupted.into_uncaught()) }))
    }
    fn rooted(&self) -> Result<Reference, CallbackFailure> {
        self.source.rooted().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::BrokenPipe,
            "NativeBoundary: Shell executor's original Application source was retired")))
    }
}
