// Copyright (C) 2019 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original SystemUI ExecutorImpl, on its constructor-selected Handler/Looper.
//! Neither the executor nor its tokens own another queue, timer or thread.
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_handler_runtime::{CallbackFailure, CallbackToken, Handler, HandlerError,
    MessageOptions, MessageQueue, ObjectToken, TypedEventDispatcher, TypedHandler};
use std::sync::Arc;

/// The actual Runnable allocation, shared by callers and accepted Messages.
/// Stored inward callbacks capture weak enclosing objects; their actual posts
/// acquire an outer strong source before queue admission.
pub struct Runnable {
    callback: CallbackToken,
    body: Box<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>,
}
impl Runnable {
    pub fn new(body: impl Fn() -> Result<(), CallbackFailure> + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self { callback: CallbackToken::new(), body: Box::new(body) })
    }
    pub(crate) fn run(&self) -> Result<(), CallbackFailure> { (self.body)() }
}

/// Original ExecutionToken's Runnable and its enclosing executor's SAME
/// Handler. Dropping this return value does not cancel accepted delayed work.
/// The final source outlives the foreign Runnable/Handler field releases.
pub struct ExecutionToken {
    runnable: Arc<Runnable>,
    handler: Handler,
    identity: ObjectToken,
    source: SharedReference,
}
impl ExecutionToken {
    /// The original returned cancellation Runnable removes callbacks/messages
    /// with this same Message.obj identity; it neither runs nor clears runnable.
    pub fn run(&self) -> Result<(), CallbackFailure> {
        self.handler.remove_callbacks_and_messages(Some(self.identity))
            .map(|_| ()).map_err(|error| handler_failure(error))
    }
}
enum Work { Runnable(Arc<Runnable>), Token(Arc<ExecutionToken>) }
struct MessageWork { what: i32, work: Work }
struct Dispatcher;
impl TypedEventDispatcher<Arc<MessageWork>> for Dispatcher {
    fn dispatch(&self, work: Arc<MessageWork>) {
        self.try_dispatch(work).expect("original SystemUI Runnable error leaves Handler dispatch");
    }
    fn try_dispatch(&self, work: Arc<MessageWork>) -> Result<(), CallbackFailure> {
        match &work.work {
            // Handler dispatches posted callbacks before its message callback.
            Work::Runnable(runnable) => runnable.run(),
            Work::Token(token) if work.what == 0 => token.runnable.run(),
            Work::Token(_) => Err(native_throwable_sdk::illegal_state_message(Some(
                &format!("Unrecognized message: {}", work.what).encode_utf16().collect::<Vec<_>>()))),
        }
    }
}

/// Original final Handler field. The Application issuer is inward only; an
/// accepted operation has its own source held by the resident Pending owner.
pub struct ExecutorImpl {
    handler: TypedHandler<Arc<MessageWork>>,
    source: SourceBinding,
}
impl ExecutorImpl {
    pub(crate) fn handler(&self) -> &Handler { self.handler.handler() }

    pub(crate) fn queue(&self) -> MessageQueue { self.handler().queue() }

    pub fn new(queue: &MessageQueue, source: SourceBinding) -> Arc<Self> {
        // Exactly the original new Handler(looper, this::onHandleMessage).
        let handler = queue.create_handler(false, false);
        Self::from_handler(handler, source)
    }

    /// Immediate HandlerExecutor calls use the original Context Handler.
    pub(crate) fn from_handler(handler: Handler, source: SourceBinding) -> Arc<Self> {
        Arc::new(Self { handler: handler.typed(Arc::new(Dispatcher)), source })
    }
    pub fn execute(&self, command: Arc<Runnable>) -> Result<(), CallbackFailure> {
        let source = self.rooted()?;
        self.execute_with_source(command, &source)
    }
    /// Original Handler callback used for watcher delivery. Handler's false
    /// return on queue shutdown is ignored by the caller, including front posts.
    pub(crate) fn post_callback(&self, command: Arc<Runnable>, front: bool)
        -> Result<(), CallbackFailure> {
        let source = self.rooted()?;
        let options = MessageOptions { callback_token: Some(command.callback), ..Default::default() };
        let work = Arc::new(MessageWork { what: 0, work: Work::Runnable(command) });
        let accepted = if front {
            self.handler.send_message_at_front_with_source(work, options, &source)
        } else {
            self.handler.send_message_with_source(work, options, &source)
        };
        match accepted {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(handler_failure(error)),
        }
    }

    /// Same execute body with the actual caller's stronger enclosing-Service
    /// lease. ImageWallpaper acquires this before escaping its CanvasEngine.
    pub(crate) fn execute_with_source(&self, command: Arc<Runnable>, source: &Reference)
        -> Result<(), CallbackFailure> {
        let options = MessageOptions { callback_token: Some(command.callback),
            ..MessageOptions::default() };
        let work = Arc::new(MessageWork { what: 0, work: Work::Runnable(command) });
        match self.handler.send_message_with_source(work, options, source) {
            Ok(()) => Ok(()),
            // Only Handler.post's actual false becomes this original exception.
            Err(HandlerError::QueueClosed) => Err(self.handler.handler()
                .executor_rejected("android.os.Handler")),
            Err(error) => Err(handler_failure(error)),
        }
    }
    /// The actual Image caller supplies milliseconds (TimeUnit.MILLISECONDS).
    /// Original Handler clamps a negative delay to zero; its false is ignored.
    pub fn execute_delayed(&self, command: Arc<Runnable>, delay_ms: i64)
        -> Result<Arc<ExecutionToken>, CallbackFailure> {
        let source = self.source.rooted_shared().ok_or_else(source_retired)?;
        self.execute_delayed_with_source(command, delay_ms, &source)
    }
    pub(crate) fn execute_delayed_with_source(&self, command: Arc<Runnable>, delay_ms: i64,
        source: &SharedReference) -> Result<Arc<ExecutionToken>, CallbackFailure> {
        let token = Arc::new(ExecutionToken { runnable: command,
            handler: self.handler.handler().clone(), identity: ObjectToken::new(),
            source: source.clone() });
        let work = Arc::new(MessageWork { what: 0, work: Work::Token(token.clone()) });
        let options = MessageOptions { what: 0, object_token: Some(token.identity),
            ..MessageOptions::default() };
        match self.handler.send_message_delayed_with_source(work, delay_ms.max(0) as u64,
            options, source.as_reference()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(token),
            Err(error) => Err(handler_failure(error)),
        }
    }
    fn rooted(&self) -> Result<Reference, CallbackFailure> {
        self.source.rooted().ok_or_else(source_retired)
    }
}
fn source_retired() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "Native SystemUI executor source is retired"))
}
fn handler_failure(error: HandlerError) -> CallbackFailure {
    match error {
        HandlerError::CallbackFailed(original) => original,
        other => CallbackFailure::new(other),
    }
}

/// Original @LongRunning provider. The singleton cache remains on the real
/// SysUI component; this body constructs/starts only when that provider runs.
pub fn provide_long_running_looper()
    -> Result<(Arc<native_handler_runtime::HandlerThread>, MessageQueue), CallbackFailure> {
    let thread = Arc::new(native_handler_runtime::HandlerThread::construct("SysUiLng", 10)
        .map_err(native_handler_runtime::callback_failure_from_io)?);
    thread.start_constructed().map_err(native_handler_runtime::callback_failure_from_io)?;
    let queue = thread.looper_queue().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    queue.set_slow_log_thresholds(2500, 2500);
    Ok((thread, queue))
}

/// Original @Background provider. Its component-scoped cache invokes this only
/// once; it does not share the distinct SysUiLng queue or create an extra worker.
pub fn provide_background_looper()
    -> Result<(Arc<native_handler_runtime::HandlerThread>, MessageQueue), CallbackFailure> {
    let thread = Arc::new(native_handler_runtime::HandlerThread::construct("SysUiBg", 10)
        .map_err(native_handler_runtime::callback_failure_from_io)?);
    thread.start_constructed().map_err(native_handler_runtime::callback_failure_from_io)?;
    let queue = thread.looper_queue().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    queue.set_slow_log_thresholds(1000, 1000);
    Ok((thread, queue))
}

/// Original non-@Singleton Background Handler provider. The caller supplies the
/// component-cached Background Looper, so every Handler targets that same queue.
pub fn provide_background_handler(queue: &MessageQueue) -> Handler {
    queue.create_handler(false, false)
}
