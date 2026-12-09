// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! One DisplayPolicy listener identity shared by legacy AppTransition and
//! ATMS TransitionController; each callback posts to Policy's UiThread Handler.

use crate::native_activity_task_manager::ActivityTaskAppTransitionListener;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError, HandlerExecutor};
use crate::native_statusbar::internal::StatusBarManagerInternal;
use native_monitor_client::Monitor;
use crate::window_manager::display_policy::cached_status_bar_manager_internal;
use std::{
    io,
    sync::{Arc, Mutex},
};

enum TransitionEvent { Pending, Cancelled, Finished }

#[allow(dead_code)]
pub(in crate::window_manager) struct DisplayPolicyAppTransitionListener {
    context: NativeApplicationContext,
    display_id: i32,
    handler: Handler,
    // Shared members of the same DisplayPolicy, also used by its other posted calls.
    service_acquire_lock: Arc<Monitor>,
    status_bar: Arc<Mutex<Option<StatusBarManagerInternal>>>,
}

impl ActivityTaskAppTransitionListener for DisplayPolicyAppTransitionListener {
    fn on_app_transition_starting_locked(self: Arc<Self>, start: i64, duration: i64)
        -> Result<(), CallbackFailure> {
        self.on_starting(start, duration).map(|_| ()).map_err(|error| match error {
            HandlerError::CallbackFailed(failure) => failure,
            error => CallbackFailure::new(error),
        })
    }

    fn on_app_transition_finished_locked(self: Arc<Self>, _token: &binder::SpIBinder)
        -> Result<(), CallbackFailure> {
        self.on_finished().map_err(|error| match error {
            HandlerError::CallbackFailed(failure) => failure,
            error => CallbackFailure::new(error),
        })
    }
}

#[allow(dead_code)]
impl DisplayPolicyAppTransitionListener {
    pub(in crate::window_manager) fn new(
        context: NativeApplicationContext,
        display_id: i32,
        handler: Handler,
        service_acquire_lock: Arc<Monitor>,
        status_bar: Arc<Mutex<Option<StatusBarManagerInternal>>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            context,
            display_id,
            handler,
            service_acquire_lock,
            status_bar,
        })
    }

    fn status_bar(&self) -> Option<StatusBarManagerInternal> {
        cached_status_bar_manager_internal(&self.service_acquire_lock, &self.status_bar)
    }

    fn post(self: &Arc<Self>, event: TransitionEvent) -> Result<(), HandlerError> {
        let owner = Arc::clone(self);
        match HandlerExecutor::new(&self.handler).execute_fallible(move || {
            let Some(status_bar) = owner.status_bar() else { return Ok(()) };
            match event {
                TransitionEvent::Pending => status_bar.app_transition_pending(owner.display_id),
                TransitionEvent::Cancelled => status_bar.app_transition_cancelled(owner.display_id),
                TransitionEvent::Finished => status_bar.app_transition_finished(owner.display_id),
            }
        }) {
            // Handler.post returning false is ignored by the original listener.
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(error),
        }
    }

    pub(in crate::window_manager) fn on_pending(self: &Arc<Self>) -> Result<(), HandlerError> {
        self.post(TransitionEvent::Pending)
    }

    pub(in crate::window_manager) fn on_cancelled(self: &Arc<Self>) -> Result<(), HandlerError> {
        self.post(TransitionEvent::Cancelled)
    }

    pub(in crate::window_manager) fn on_finished(self: &Arc<Self>) -> Result<(), HandlerError> {
        self.post(TransitionEvent::Finished)
    }

    pub(in crate::window_manager) fn on_starting(
        self: &Arc<Self>,
        start_time: i64,
        duration: i64,
    ) -> Result<i32, HandlerError> {
        // The original Runnable evaluates Context.getDisplayId on the UI thread,
        // not at registration or before the Handler post.
        let owner = Arc::clone(self);
        match HandlerExecutor::new(&self.handler).execute_fallible(move || {
            let Some(status_bar) = owner.status_bar() else { return Ok(()) };
            let id = owner.context.get_display_id().map_err(|error|
                CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))?;
            status_bar.app_transition_starting(id, start_time, duration)
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(0),
            Err(error) => Err(error),
        }
    }
}
