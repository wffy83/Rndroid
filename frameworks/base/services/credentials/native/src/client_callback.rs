// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Framework callback transport for CredentialManager.
//!
//! Result/error callbacks retain the public API's exact caller-executor behavior. Selector launch
//! and clear-state success retain API-34's direct Binder-callback locations. Binder identity is
//! cleared only around the same executor submissions as the Java transports; this crate creates no
//! executor, Handler, Looper, or worker thread.

#![allow(missing_docs)]

#[cfg(native_services_image)]
use native_framework::native_binder_process;

use binder::{BinderFeatures, Interface, SpIBinder, Strong};
use native_binder_process::BinderCallingIdentity;
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::INativeCredentialCallback::{
    BnNativeCredentialCallback, INativeCredentialCallback,
};
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::NativeCredentialFinalResponse::NativeCredentialFinalResponse;
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::NativePrepareGetResponse::NativePrepareGetResponse;
use std::sync::Arc;

pub trait CredentialCallbackExecutor: Send + Sync {
    fn execute(&self, callback: Box<dyn FnOnce() + Send>) -> Result<(), String>;
}

pub trait CredentialClientCallbackHandler: Send + Sync {
    fn on_pending_intent(&self, pending_intent: SpIBinder);
    fn on_prepare_response(&self, response: NativePrepareGetResponse);
    fn on_response(&self, response: NativeCredentialFinalResponse);
    fn on_success(&self);
    fn on_error(&self, error_type: String, message: String);
    fn on_dispatch_rejected(&self, error: String);
}

pub struct NativeCredentialClientCallback {
    executor: Arc<dyn CredentialCallbackExecutor>,
    handler: Arc<dyn CredentialClientCallbackHandler>,
    success_on_caller_executor: bool,
}

impl NativeCredentialClientCallback {
    /// Creates the API-34 callback transport for the caller's supplied executor. No system_server
    /// executor or process-global fallback is permitted here.
    pub fn for_caller_executor(
        executor: Arc<dyn CredentialCallbackExecutor>,
        handler: Arc<dyn CredentialClientCallbackHandler>,
    ) -> Self {
        Self {
            executor,
            handler,
            success_on_caller_executor: true,
        }
    }

    /// Creates API-34's clear-state transport. Its success path directly invokes the receiver on
    /// the incoming Binder callback thread; only its error path uses the caller executor. This is
    /// intentionally different from the set-enabled success transport.
    pub fn for_clear_credential_state(
        executor: Arc<dyn CredentialCallbackExecutor>,
        handler: Arc<dyn CredentialClientCallbackHandler>,
    ) -> Self {
        Self {
            executor,
            handler,
            success_on_caller_executor: false,
        }
    }

    pub fn into_binder(self) -> Strong<dyn INativeCredentialCallback> {
        BnNativeCredentialCallback::new_binder(self, BinderFeatures::default())
    }

    fn submit(&self, callback: Box<dyn FnOnce() + Send>) {
        let _identity = BinderCallingIdentity::clear();
        if let Err(error) = self.executor.execute(callback) {
            self.handler.on_dispatch_rejected(error);
        }
    }
}

impl Interface for NativeCredentialClientCallback {}

impl INativeCredentialCallback for NativeCredentialClientCallback {
    fn r#onPendingIntent(&self, pending_intent: &SpIBinder) -> binder::Result<()> {
        // Get/Create transports call Context.startIntentSender directly from the incoming Binder
        // callback. Prepare-get's pending-use transport likewise forwards directly to its installed
        // show callback. Neither path submits the PendingIntent itself to the caller executor.
        self.handler.on_pending_intent(pending_intent.clone());
        Ok(())
    }

    fn r#onPrepareResponse(&self, response: &NativePrepareGetResponse) -> binder::Result<()> {
        let handler = self.handler.clone();
        let response = response.clone();
        self.submit(Box::new(move || handler.on_prepare_response(response)));
        Ok(())
    }

    fn r#onResponse(&self, response: &NativeCredentialFinalResponse) -> binder::Result<()> {
        let handler = self.handler.clone();
        let response = response.clone();
        self.submit(Box::new(move || handler.on_response(response)));
        Ok(())
    }

    fn r#onSuccess(&self) -> binder::Result<()> {
        let handler = self.handler.clone();
        if self.success_on_caller_executor {
            self.submit(Box::new(move || handler.on_success()));
        } else {
            let _identity = BinderCallingIdentity::clear();
            handler.on_success();
        }
        Ok(())
    }

    fn r#onError(&self, error_type: &str, message: &str) -> binder::Result<()> {
        let handler = self.handler.clone();
        let error_type = error_type.to_owned();
        let message = message.to_owned();
        self.submit(Box::new(move || handler.on_error(error_type, message)));
        Ok(())
    }
}
