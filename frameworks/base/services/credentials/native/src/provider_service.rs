// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native `CredentialProviderService` Binder adapter.
//!
//! API-34 dispatches every provider entry point through the provider application's existing main
//! Looper. This adapter preserves that location while allowing the provider implementation to
//! retain the typed callback for its normal asynchronous completion; it creates no executor or
//! thread of its own.

#![allow(missing_docs)]

use crate::CredentialScheduler;
use binder::{BinderFeatures, Interface, Strong};
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::INativeCredentialProvider::{
    BnNativeCredentialProvider, INativeCredentialProvider,
};
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::INativeCredentialProviderCallback::INativeCredentialProviderCallback;
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::INativeCredentialCancellation::{
    BnNativeCredentialCancellation, INativeCredentialCancellation,
};
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::NativeCredentialProviderRequest::NativeCredentialProviderRequest;
use std::sync::{Arc, Mutex, MutexGuard};

pub trait CredentialProviderHandler: Send + Sync {
    fn on_begin_get(
        &self,
        request: NativeCredentialProviderRequest,
        cancellation: Arc<ProviderCancellationSignal>,
        callback: Strong<dyn INativeCredentialProviderCallback>,
    );

    fn on_begin_create(
        &self,
        request: NativeCredentialProviderRequest,
        cancellation: Arc<ProviderCancellationSignal>,
        callback: Strong<dyn INativeCredentialProviderCallback>,
    );

    fn on_clear(
        &self,
        request: NativeCredentialProviderRequest,
        cancellation: Arc<ProviderCancellationSignal>,
        callback: Strong<dyn INativeCredentialProviderCallback>,
    );
}

#[derive(Default)]
struct ProviderCancellationState {
    canceled: bool,
    listener: Option<Box<dyn FnOnce() + Send>>,
}

/// Provider-process projection of API-34's `CancellationSignal`.
///
/// The system_server transport is sent before work is enqueued on the provider main Looper. A
/// listener installed after a racing cancel is invoked immediately, while a listener installed
/// first is taken and invoked exactly once by the Binder cancellation transaction. This object
/// owns no thread or queue.
#[derive(Default)]
pub struct ProviderCancellationSignal {
    state: Mutex<ProviderCancellationState>,
}

impl ProviderCancellationSignal {
    fn state(&self) -> MutexGuard<'_, ProviderCancellationState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn is_canceled(&self) -> bool {
        self.state().canceled
    }

    /// Replaces the not-yet-fired listener. Provider implementations normally install this from
    /// their main-Looper callback. If cancellation already won the race, the listener runs on the
    /// installing thread before this method returns, matching `CancellationSignal`.
    pub fn set_on_cancel_listener(&self, listener: Option<Box<dyn FnOnce() + Send>>) {
        let listener = {
            let mut state = self.state();
            if state.canceled {
                listener
            } else {
                state.listener = listener;
                None
            }
        };
        if let Some(listener) = listener {
            listener();
        }
    }

    fn cancel(&self) {
        let listener = {
            let mut state = self.state();
            if state.canceled {
                return;
            }
            state.canceled = true;
            state.listener.take()
        };
        if let Some(listener) = listener {
            listener();
        }
    }
}

struct ProviderCancellationTransport {
    signal: Arc<ProviderCancellationSignal>,
}

impl Interface for ProviderCancellationTransport {}

impl INativeCredentialCancellation for ProviderCancellationTransport {
    fn r#cancel(&self) -> binder::Result<()> {
        self.signal.cancel();
        Ok(())
    }
}

fn dispatch_get(
    handler: &dyn CredentialProviderHandler,
    request: NativeCredentialProviderRequest,
    cancellation: Arc<ProviderCancellationSignal>,
    callback: Strong<dyn INativeCredentialProviderCallback>,
) {
    handler.on_begin_get(request, cancellation, callback);
}

fn dispatch_create(
    handler: &dyn CredentialProviderHandler,
    request: NativeCredentialProviderRequest,
    cancellation: Arc<ProviderCancellationSignal>,
    callback: Strong<dyn INativeCredentialProviderCallback>,
) {
    handler.on_begin_create(request, cancellation, callback);
}

fn dispatch_clear(
    handler: &dyn CredentialProviderHandler,
    request: NativeCredentialProviderRequest,
    cancellation: Arc<ProviderCancellationSignal>,
    callback: Strong<dyn INativeCredentialProviderCallback>,
) {
    handler.on_clear(request, cancellation, callback);
}

pub struct NativeCredentialProviderService {
    handler: Arc<dyn CredentialProviderHandler>,
    main: Arc<dyn CredentialScheduler>,
}

impl NativeCredentialProviderService {
    /// Creates the ProviderService transport using that application's existing main Looper.
    /// The supplied scheduler must enqueue asynchronous main-Looper messages, matching API-34's
    /// `new Handler(Looper.getMainLooper(), null, true)` so synchronization barriers do not delay
    /// provider entry points. Callers must not substitute a private executor or background queue.
    pub fn for_provider_main_looper(
        handler: Arc<dyn CredentialProviderHandler>,
        main: Arc<dyn CredentialScheduler>,
    ) -> Self {
        Self { handler, main }
    }

    pub fn into_binder(self) -> Strong<dyn INativeCredentialProvider> {
        BnNativeCredentialProvider::new_binder(self, BinderFeatures::default())
    }

    fn post(
        &self,
        request: &NativeCredentialProviderRequest,
        callback: &Strong<dyn INativeCredentialProviderCallback>,
        dispatch: fn(
            &dyn CredentialProviderHandler,
            NativeCredentialProviderRequest,
            Arc<ProviderCancellationSignal>,
            Strong<dyn INativeCredentialProviderCallback>,
        ),
    ) {
        let cancellation = Arc::new(ProviderCancellationSignal::default());
        let cancellation_transport = BnNativeCredentialCancellation::new_binder(
            ProviderCancellationTransport {
                signal: cancellation.clone(),
            },
            BinderFeatures::default(),
        );
        // CredentialProviderService delivers the transport synchronously from the incoming Binder
        // call, before it enqueues the provider callback on the application main Looper.
        if callback.r#onCancellable(&cancellation_transport).is_err() {
            cancellation.cancel();
            return;
        }
        let handler = self.handler.clone();
        let request = request.clone();
        let callback_for_main = callback.clone();
        if self
            .main
            .schedule(
                0,
                Box::new(move || {
                    dispatch(handler.as_ref(), request, cancellation, callback_for_main)
                }),
            )
            .is_err()
        {
            // `CredentialProviderService` sends the main-Looper message after publishing the
            // cancellation transport and does not synthesize a provider callback if enqueueing
            // fails. A rejected app main queue therefore remains a canceled/unavailable provider
            // path for system_server's existing timeout/death handling, rather than an invented
            // TYPE_UNKNOWN response.
            cancellation_transport.r#cancel().ok();
        }
    }
}

impl Interface for NativeCredentialProviderService {}

impl INativeCredentialProvider for NativeCredentialProviderService {
    fn r#onBeginGetCredential(
        &self,
        request: &NativeCredentialProviderRequest,
        callback: &Strong<dyn INativeCredentialProviderCallback>,
    ) -> binder::Result<()> {
        self.post(request, callback, dispatch_get);
        Ok(())
    }

    fn r#onBeginCreateCredential(
        &self,
        request: &NativeCredentialProviderRequest,
        callback: &Strong<dyn INativeCredentialProviderCallback>,
    ) -> binder::Result<()> {
        self.post(request, callback, dispatch_create);
        Ok(())
    }

    fn r#onClearCredentialState(
        &self,
        request: &NativeCredentialProviderRequest,
        callback: &Strong<dyn INativeCredentialProviderCallback>,
    ) -> binder::Result<()> {
        self.post(request, callback, dispatch_clear);
        Ok(())
    }
}
