// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! ContextImpl.mContentResolver delayed provider removal on ActivityThread's existing H Looper.
use crate::native_content_runtime::{ContentError, ContentResolverScheduler, ContentRuntimeDiagnostics,
    ScheduledRemoval};
use native_handler_runtime::{CallbackFailure, CallbackToken, Handler, HandlerError, MessageOptions, TypedEventDispatcher,
    TypedHandler};
use std::sync::Arc;

struct ReleaseTask(Option<Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>>);
struct ReleaseDispatcher;
impl TypedEventDispatcher<ReleaseTask> for ReleaseDispatcher {
    fn dispatch(&self, event: ReleaseTask) {
        self.try_dispatch(event).expect("ActivityThread REMOVE_PROVIDER failed");
    }
    fn try_dispatch(&self, mut event: ReleaseTask) -> Result<(), CallbackFailure> {
        event.0.take().map_or(Ok(()), |task| task())
    }
}

pub(super) struct MainContentResolverScheduler {
    handler: TypedHandler<ReleaseTask>,
}
impl MainContentResolverScheduler {
    pub(super) fn new(main: &Handler) -> Self {
        Self { handler: main.typed(Arc::new(ReleaseDispatcher)) }
    }
}
struct ReleaseCancellation { handler: Handler, callback: CallbackToken }
impl ScheduledRemoval for ReleaseCancellation {
    fn cancel(&mut self) { self.handler.remove_callbacks(self.callback, None); }
}
impl ContentResolverScheduler for MainContentResolverScheduler {
    fn schedule(&self, delay_millis: u64,
        task: Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>)
        -> Result<Box<dyn ScheduledRemoval>, ContentError> {
        let callback = CallbackToken::new();
        match self.handler.send_delayed(ReleaseTask(Some(task)), delay_millis,
            MessageOptions { callback_token: Some(callback), ..MessageOptions::default() }) {
            // ActivityThread ignores sendMessageDelayed's false return. The release
            // counts and removePending assignment already happened in the caller.
            Ok(()) | Err(HandlerError::QueueClosed) => {},
            Err(HandlerError::CallbackFailed(error)) => return Err(ContentError::Original(error)),
            Err(error) => return Err(ContentError::Original(CallbackFailure::new(error))),
        }
        Ok(Box::new(ReleaseCancellation {
            handler: self.handler.handler().clone(), callback,
        }))
    }
}

pub(super) struct AppContentResolverDiagnostics;
impl ContentRuntimeDiagnostics for AppContentResolverDiagnostics {
    fn record(&self, detail: &str) {
        crate::native_log_output::error(crate::native_log_output::MAIN, "ContentResolver", detail);
    }
}
