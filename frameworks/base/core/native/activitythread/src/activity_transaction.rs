// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ClientTransaction and its platform-owned request objects, on the existing H.
//! No APP Rust trait or extra scheduler is introduced by this internal request protocol.
use super::activity_main_dispatcher::MainActivityThreadDispatcher;
use super::activity_transaction_actions::PendingTransactionActions;
use super::activity_transaction_helper::UNDEFINED;
use super::ActivityThreadDispatcher;
use binder::SpIBinder;
use native_handler_runtime::CallbackFailure;
use std::{fmt, sync::Arc};

pub(super) trait ClientTransactionItem: Send + Sync + fmt::Debug {
    // These defaults are the original BaseClientRequest empty methods, not substitute
    // lifecycle implementations. Every concrete item must provide its real execute body.
    fn pre_execute(self: Arc<Self>, _client: &ActivityThreadDispatcher, _token: Option<&SpIBinder>)
        -> Result<(), CallbackFailure> { Ok(()) }
    fn execute(&self, client: &MainActivityThreadDispatcher, token: Option<&SpIBinder>,
        pending: &PendingTransactionActions) -> Result<(), CallbackFailure>;
    fn post_execute(&self, _client: &MainActivityThreadDispatcher, _token: Option<&SpIBinder>,
        _pending: &PendingTransactionActions) -> Result<(), CallbackFailure> { Ok(()) }
    fn post_execution_state(&self) -> i32 { UNDEFINED }
    fn should_have_defined_pre_execution_state(&self) -> bool { true }
}

pub(super) trait ActivityLifecycleItem: ClientTransactionItem {
    fn target_state(&self) -> i32;
}

#[derive(Debug)]
pub(super) struct ClientTransaction {
    activity_token: Option<SpIBinder>,
    callbacks: Option<Vec<Option<Arc<dyn ClientTransactionItem>>>>,
    lifecycle_request: Option<Arc<dyn ActivityLifecycleItem>>,
}

impl ClientTransaction {
    pub(super) fn new(activity_token: Option<SpIBinder>,
        callbacks: Option<Vec<Option<Arc<dyn ClientTransactionItem>>>>,
        lifecycle_request: Option<Arc<dyn ActivityLifecycleItem>>) -> Self {
        Self { activity_token, callbacks, lifecycle_request }
    }

    pub(super) fn activity_token(&self) -> Option<&SpIBinder> { self.activity_token.as_ref() }
    pub(super) fn callbacks(&self) -> Option<&[Option<Arc<dyn ClientTransactionItem>>]> {
        self.callbacks.as_deref()
    }
    pub(super) fn lifecycle_request(&self) -> Option<&Arc<dyn ActivityLifecycleItem>> {
        self.lifecycle_request.as_ref()
    }

    // ClientTransactionHandler.executeTransaction and ApplicationThread.scheduleTransaction
    // both call this ordered prefix on their original invoking thread, before H execution.
    pub(super) fn pre_execute(&self, client: &ActivityThreadDispatcher)
        -> Result<(), CallbackFailure> {
        let target = self.lifecycle_request().map(|item| item.target_state());
        super::activity_transaction_executor::activity_window_diag("transaction.pre_execute.enter", None,
            format_args!("token_present={} lifecycle_target={target:?} callbacks={}",
                self.activity_token().is_some(), self.callbacks().map_or(0, <[_]>::len)), None);
        let result = (|| {
        if let Some(callbacks) = self.callbacks() {
            for item in callbacks {
                item.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .clone().pre_execute(client, self.activity_token())?;
            }
        }
        if let Some(item) = self.lifecycle_request() {
            item.clone().pre_execute(client, self.activity_token())?;
        }
        Ok(())
        })();
        super::activity_transaction_executor::activity_window_diag("transaction.pre_execute.return", None,
            format_args!("lifecycle_target={target:?} ok={}", result.is_ok()), result.as_ref().err());
        result
    }

    pub(super) fn last_callback_requesting_state(&self) -> Result<Option<usize>, CallbackFailure> {
        let Some(callbacks) = self.callbacks() else { return Ok(None); };
        let mut last_requested_state = UNDEFINED;
        let mut last_requesting_callback = None;
        for (index, item) in callbacks.iter().enumerate().rev() {
            let item = item.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let state = item.post_execution_state();
            if state == UNDEFINED { continue; }
            if last_requested_state != UNDEFINED && last_requested_state != state { break; }
            last_requested_state = state;
            last_requesting_callback = Some(index);
        }
        Ok(last_requesting_callback)
    }

    pub(super) fn lifecycle_request_is(&self, item: &Arc<dyn ClientTransactionItem>) -> bool {
        self.lifecycle_request().map_or(false, |request| {
            // The same concrete item is projected through two original interfaces. Compare
            // its allocation data identity, not unrelated trait vtable addresses or values.
            std::ptr::eq(Arc::as_ptr(request) as *const (), Arc::as_ptr(item) as *const ())
        })
    }
}
