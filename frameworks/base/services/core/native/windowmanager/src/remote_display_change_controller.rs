// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Per-display remote rotation callbacks, serialized on the original WMS H.


use crate::window_manager::wms_instance::WindowManagerService;
use native_framework::{native_display_area_info::DisplayAreaInfo, native_display_change::Callback,
    native_handler_runtime::{CallbackFailure, CallbackToken, HandlerError, MessageOptions,
        ObjectToken, TypedEventDispatcher}, native_log_output,
    native_window_container_transaction::WindowContainerTransaction};
use std::sync::{Arc, Mutex, Weak};

type Transaction = Option<Arc<WindowContainerTransaction>>;
type Continuation = Box<dyn FnOnce(Transaction) -> Result<(), CallbackFailure> + Send>;
const TIMEOUT_MILLIS: u64 = 800;
const TAG: &str = "RemoteDisplayChangeController";

struct PendingChange {
    identity: ObjectToken,
    resume: Continuation,
}

/// Distinct per-display controller. The pending list and its timeout belong to WMS.
pub(in crate::window_manager) struct RemoteDisplayChangeController {
    service: Weak<WindowManagerService>,
    display_id: i32,
    timeout: CallbackToken,
    callbacks: Mutex<Vec<PendingChange>>,
}

struct ContinueChange {
    controller: Arc<RemoteDisplayChangeController>,
    service: Arc<WindowManagerService>,
    reply: Option<(ObjectToken, Transaction)>,
}

struct DisplayChangeDispatch;
impl TypedEventDispatcher<ContinueChange> for DisplayChangeDispatch {
    fn dispatch(&self, _: ContinueChange) { unreachable!("fallible WMS display change callback") }

    fn try_dispatch(&self, event: ContinueChange) -> Result<(), CallbackFailure> {
        let lock = event.service.global_lock_for_animator()?;
        lock.with_lock(|| match event.reply {
            Some((identity, transaction)) => event.controller.resume_through(&event.service,
                identity, transaction),
            None => event.controller.on_continue_timed_out(),
        })
    }
}

impl RemoteDisplayChangeController {
    pub(in crate::window_manager) fn new(service: &Arc<WindowManagerService>, display_id: i32) -> Arc<Self> {
        Arc::new(Self { service: Arc::downgrade(service), display_id, timeout: CallbackToken::new(),
            callbacks: Mutex::new(Vec::new()) })
    }

    pub(in crate::window_manager) fn is_waiting_for_remote_display_change(&self) -> bool {
        !self.callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty()
    }

    /// Registers the original continuation under the WMS lock before asking Shell to rotate.
    pub(in crate::window_manager) fn perform_remote_display_change(self: &Arc<Self>, from_rotation: i32,
        to_rotation: i32, info: Option<Arc<DisplayAreaInfo>>, resume: Continuation)
        -> Result<bool, CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let Some(remote) = service.display_change_controller_for_rotation() else { return Ok(false); };
        let identity = ObjectToken::new();
        self.callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(PendingChange { identity, resume });
        let owner = self.clone();
        let callback = Callback::new(move |transaction| owner.post_resume(identity, transaction));
        let handler = service.handler_for_display_rotation();
        handler.remove_callbacks(self.timeout, None);
        let timeout = ContinueChange { controller: self.clone(), service: service.clone(), reply: None };
        let posted = handler.typed(Arc::new(DisplayChangeDispatch)).send_delayed(timeout, TIMEOUT_MILLIS,
            MessageOptions { callback_token: Some(self.timeout), ..MessageOptions::default() });
        if let Err(error) = ignore_closed_handler(posted) {
            self.remove_callback(identity);
            return Err(error);
        }
        match remote.on_display_change(self.display_id, from_rotation, to_rotation, info, Some(callback)) {
            Ok(()) => Ok(true),
            Err(failure) if failure.remote_exception => {
                self.remove_callback(identity);
                native_log_output::error_record(native_log_output::SYSTEM, TAG,
                    &format!("Exception while dispatching remote display-change: {}", failure.original));
                Ok(false)
            }
            Err(failure) => {
                self.remove_callback(identity);
                Err(failure.original)
            }
        }
    }

    fn post_resume(self: &Arc<Self>, identity: ObjectToken, transaction: Transaction)
        -> Result<(), CallbackFailure> {
        let Some(service) = self.service.upgrade() else { return Ok(()); };
        let lock = service.global_lock_for_animator()?;
        lock.with_lock(|| {
            let still_pending = self.callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter().any(|callback| callback.identity == identity);
            if !still_pending { return Ok(()); }
            let handler = service.handler_for_display_rotation();
            let event = ContinueChange { controller: self.clone(), service,
                reply: Some((identity, transaction)) };
            ignore_closed_handler(handler.typed(Arc::new(DisplayChangeDispatch)).send(event,
                MessageOptions { callback_token: Some(CallbackToken::new()), ..MessageOptions::default() }))
        })
    }

    fn remove_callback(&self, identity: ObjectToken) {
        let removed = {
            let mut callbacks = self.callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            callbacks.iter().position(|callback| callback.identity == identity)
                .map(|index| callbacks.remove(index))
        };
        drop(removed);
    }

    fn resume_through(&self, service: &WindowManagerService, identity: ObjectToken,
        transaction: Transaction) -> Result<(), CallbackFailure> {
        let (mut ready, empty) = {
            let mut callbacks = self.callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(index) = callbacks.iter().position(|callback| callback.identity == identity)
                else { return Ok(()); };
            let ready = callbacks.drain(..=index).collect::<Vec<_>>();
            (ready, callbacks.is_empty())
        };
        if empty { service.handler_for_display_rotation().remove_callbacks(self.timeout, None); }
        let current = ready.pop().expect("existing display callback was drained");
        for older in ready { (older.resume)(None)?; }
        (current.resume)(transaction)
    }

    fn on_continue_timed_out(&self) -> Result<(), CallbackFailure> {
        native_log_output::error_record(native_log_output::SYSTEM, TAG,
            "RemoteDisplayChange timed-out, UI might get messed-up after this.");
        let callbacks = std::mem::take(&mut *self.callbacks.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner));
        // Release the pending gate before resuming config. Only the callback for the
        // latest rotation proceeds, even when several requests timed out together.
        for callback in callbacks { (callback.resume)(None)?; }
        Ok(())
    }
}

fn ignore_closed_handler(result: Result<(), HandlerError>) -> Result<(), CallbackFailure> {
    match result {
        Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
        Err(HandlerError::CallbackFailed(failure)) => Err(failure),
        Err(error) => Err(CallbackFailure::new(error)),
    }
}
