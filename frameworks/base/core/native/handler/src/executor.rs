// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/HandlerExecutor.java
//   Copyright (C) 2017 The Android Open Source Project

type HandlerCallback = Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send + 'static>;
struct HandlerTask(Option<HandlerCallback>);

struct HandlerTaskDispatcher;

impl TypedEventDispatcher<HandlerTask> for HandlerTaskDispatcher {
    fn dispatch(&self, event: HandlerTask) {
        self.try_dispatch(event).expect("HandlerExecutor callback failed");
    }

    fn try_dispatch(&self, mut event: HandlerTask) -> Result<(), CallbackFailure> {
        match event.0.take() { Some(task) => task(), None => Ok(()) }
    }
}

/// Android `HandlerExecutor` semantics on an existing Handler and Looper thread.
///
/// | Field | Target / relationship / purpose / retirement |
/// |---|---|
/// | handler | same original mHandler / strong / post on the existing queue / last executor alias |
/// | original_class_name | actual constructor's immutable class fact / owned value / original text / executor retirement |
///
/// Runnable closures retain their original enclosing source. This adapter owns
/// no Thread and starts no queue.
#[derive(Clone)]
pub struct HandlerExecutor {
    handler: TypedHandler<HandlerTask>,
    // Observable original subclass name, only when supplied by its actual construction owner.
    original_class_name: Option<Arc<str>>,
}

impl HandlerExecutor {
    /// Creates an executor whose work is posted to the supplied Handler identity.
    pub fn new(handler: &Handler) -> Self {
        Self {
            handler: handler.typed(Arc::new(HandlerTaskDispatcher)),
            original_class_name: None,
        }
    }

    /// Uses actual construction-owner metadata for this same Handler, never a guessed base name.
    pub fn with_original_class_name(handler: &Handler, name: &str) -> Self {
        Self { handler: handler.typed(Arc::new(HandlerTaskDispatcher)),
            original_class_name: Some(Arc::from(name)) }
    }

    /// Original Executor throw channel. Queue rejection uses this same Handler's original
    /// constructor class fact and shared Object slot; callback CF remains the same failure.
    pub fn execute_fallible_original<F>(&self, task: F) -> Result<(), CallbackFailure>
    where F: FnOnce() -> Result<(), CallbackFailure> + Send + 'static,
    {
        match self.execute_fallible(task) {
            Ok(()) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(HandlerError::QueueClosed) => Err(self.handler.handler().executor_rejected(
                self.original_class_name.as_deref().unwrap_or(""))),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    /// Posts a Runnable carried by its actual per-post dispatcher. The same Handler identity
    /// and a fresh callback token are used; the shared queue retains the dispatcher until the
    /// original Message is recycled, including cancellation and dispatch failure.
    pub fn execute_typed<E: Send + 'static>(&self,
        dispatcher: Arc<dyn TypedEventDispatcher<E>>, event: E) -> Result<(), HandlerError> {
        self.handler.handler().typed(dispatcher).send(event, MessageOptions {
            callback_token: Some(CallbackToken::new()), ..MessageOptions::default()
        })
    }

    /// Original HandlerExecutor rejection channel for a typed Runnable. Only queue shutdown
    /// becomes RejectedExecutionException; an owned callback failure remains the same failure.
    pub fn execute_typed_original<E: Send + 'static>(&self,
        dispatcher: Arc<dyn TypedEventDispatcher<E>>, event: E) -> Result<(), CallbackFailure> {
        match self.execute_typed(dispatcher, event) {
            Ok(()) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(HandlerError::QueueClosed) => Err(self.handler.handler().executor_rejected(
                self.original_class_name.as_deref().unwrap_or(""))),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    /// Posts one Rust task, returning an error after Handler shutdown.
    pub fn execute<F>(&self, task: F) -> Result<(), HandlerError>
    where
        F: FnOnce() + Send + 'static,
    {
        self.execute_fallible(move || { task(); Ok(()) })
    }

    /// Posts a Runnable whose original unchecked failure must leave dispatch on the Looper
    /// thread. Admission/rejection remains separate from execution; no panic or worker hop is
    /// needed to transport the original owner's failure through the shared Handler ABI.
    pub fn execute_fallible<F>(&self, task: F) -> Result<(), HandlerError>
    where
        F: FnOnce() -> Result<(), CallbackFailure> + Send + 'static,
    {
        self.handler
            .send(HandlerTask(Some(Box::new(task))), MessageOptions {
                callback_token: Some(CallbackToken::new()), ..MessageOptions::default()
            })
    }

    /// Original HandlerExecutor.execute throw point, for consumers needing the Throwable
    /// rather than Handler.post's false outcome. `handler_class_name` is the source Handler's
    /// actual class, supplied by its construction owner; identity stays in the shared Runtime.
    pub fn execute_fallible_classified<F>(&self, handler_class_name: &str, task: F)
        -> Result<(), HandlerError>
    where F: FnOnce() -> Result<(), CallbackFailure> + Send + 'static,
    {
        match self.execute_fallible(task) {
            Err(HandlerError::QueueClosed) => Err(HandlerError::CallbackFailed(
                self.handler.handler().executor_rejected(handler_class_name))),
            result => result,
        }
    }
}
