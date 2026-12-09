// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Binder/session transport for the Credential owner.

#[cfg(native_services_image)]
use native_framework::native_binder_process;

use crate::{
    CredentialAuthority, CredentialScheduler, ProviderCall, SessionAction, OPERATION_CLEAR,
    OPERATION_CREATE, OPERATION_GET, OPERATION_PREPARE_GET, USER_PROVIDER_SERVICE_ACTION,
};
use binder::{
    BinderFeatures, DeathRecipient, ExceptionCode, IBinder, Interface, SpIBinder, Status,
    StatusCode, Strong,
};
use native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::INativeCredentialCallback::INativeCredentialCallback;
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::INativeCredentialCancellation::{BnNativeCredentialCancellation, INativeCredentialCancellation};
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::INativeCredentialManager::{BnNativeCredentialManager, INativeCredentialManager};
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::INativeCredentialProvider::INativeCredentialProvider;
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::INativeCredentialProviderCallback::{BnNativeCredentialProviderCallback, INativeCredentialProviderCallback};
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::INativeCredentialUiCallback::{BnNativeCredentialUiCallback, INativeCredentialUiCallback};
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::NativeCredentialDescription::NativeCredentialDescription;
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::NativeCredentialProviderInfo::NativeCredentialProviderInfo;
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::NativeCredentialProviderResponse::NativeCredentialProviderResponse;
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::NativeCredentialRequest::NativeCredentialRequest;
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::NativeCredentialUiRequest::NativeCredentialUiRequest;
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::NativeCredentialUiResult::NativeCredentialUiResult;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

const PROVIDER_REQUEST_TIMEOUT_MILLIS: u64 = 3_000;
const PROVIDER_IDLE_UNBIND_TIMEOUT_MILLIS: u64 = 5_000;

/// Existing Credential selector + ActivityManager PendingIntent consumer. The implementation
/// creates the selector Intent/ResultReceiver and asks the real ActivityManager owner for the
/// immutable activity PendingIntent. Credential passes only that Binder capability to apps.
pub trait CredentialUiConsumer: Send + Sync {
    /// Cancels any prior selector PendingIntent for `request.sessionId`, then creates the immutable
    /// replacement through the real AMS PendingIntent authority. Replacement must be atomic with
    /// respect to another request for the same session; an old selector capability must not remain
    /// usable after an authentication entry re-invokes UI.
    fn create_pending_intent(
        &self,
        request: &NativeCredentialUiRequest,
        callback: &Strong<dyn INativeCredentialUiCallback>,
    ) -> Result<SpIBinder, String>;
    fn cancel_ui(&self, session_id: u64, user_id: i32, calling_package: &str)
        -> Result<(), String>;
}

/// Provider discovery remains Package-owned; binding/unbinding remains component lifecycle-owned.
pub type ProviderConnectCallback =
    Box<dyn FnOnce(u64, Result<Strong<dyn INativeCredentialProvider>, String>) + Send>;

pub trait ProviderEndpointResolver: Send + Sync {
    /// Starts the existing ServiceConnector-equivalent asynchronous bind on its AOSP job Handler.
    /// The callback may arrive before this method returns; it must be delivered exactly once on
    /// that same Handler and carries the same per-connection token returned by this method.
    fn connect(
        &self,
        service_action: &str,
        component_name: &str,
        user_id: i32,
        binding_flags: u32,
        callback: ProviderConnectCallback,
    ) -> Result<u64, String>;
    /// Cancels an unresolved bind. Once this method returns, the resolver must suppress the
    /// callback for `connection_token`; if the callback won the race, it must have entered the
    /// callback before cancellation returns so Credential can release that connected endpoint
    /// exactly once. This is the ServiceConnector job-cancellation handoff, not a second
    /// unbind path.
    fn cancel_connect(&self, connection_token: u64);
    /// Idempotent for a connect/cancel race; connected endpoints use the 5-second AOSP idle
    /// release while failed or abandoned connects pass zero.
    fn release(
        &self,
        connection_token: u64,
        component_name: &str,
        user_id: i32,
        idle_timeout_millis: u64,
    );
}

struct ClientRegistration {
    callback: Strong<dyn INativeCredentialCallback>,
    binder: SpIBinder,
    death_recipient: Option<DeathRecipient>,
}

struct ProviderAttempt {
    user_id: i32,
    /// Set while the synchronous resolver call is in flight. A cancellation that wins before the
    /// resolver returns must defer exactly one cleanup decision until a connection token exists.
    connection_started: bool,
    connection_token: Option<u64>,
    connection_finished: bool,
    endpoint: Option<SpIBinder>,
    death_recipient: Option<DeathRecipient>,
    remote_cancellation: Option<RemoteCancellation>,
    timeout_token: Option<u64>,
}

struct RemoteCancellation {
    id: u64,
    service: Strong<dyn INativeCredentialCancellation>,
    binder: SpIBinder,
    death_recipient: Option<DeathRecipient>,
}

#[derive(Default)]
struct RuntimeState {
    clients: BTreeMap<u64, ClientRegistration>,
    attempts: BTreeMap<(u64, String), ProviderAttempt>,
    /// Attempts canceled after `connect()` began but before either the returned token or its
    /// asynchronous callback arrived. The first of those two token-producing paths consumes the
    /// marker and performs the only required cleanup.
    late_connection_cancellations: BTreeSet<(u64, String)>,
}

struct ServiceInner {
    authority: Arc<CredentialAuthority>,
    resolver: Arc<dyn ProviderEndpointResolver>,
    scheduler: Arc<dyn CredentialScheduler>,
    ui: Arc<CredentialUiAttachment>,
    runtime: Mutex<RuntimeState>,
    next_cancellation_id: AtomicU64,
}

/// One-time live attachment for the D04 selector/AMS PendingIntent consumer.
///
/// API-34 publishes `credential` from `onStart()` before the selector activity is needed. Native
/// therefore retains an owner-local capability slot instead of making D04 a service-publication
/// dependency. Until the real consumer is attached, only an operation which reaches selector UI
/// fails closed; no synthetic PendingIntent or no-op consumer is installed.
pub(crate) struct CredentialUiAttachment {
    consumer: Mutex<Option<Arc<dyn CredentialUiConsumer>>>,
}

impl CredentialUiAttachment {
    pub(crate) fn new() -> Self {
        Self {
            consumer: Mutex::new(None),
        }
    }

    pub(crate) fn attach(&self, consumer: Arc<dyn CredentialUiConsumer>) -> Result<(), String> {
        let mut attached = self
            .consumer
            .lock()
            .map_err(|_| "Credential selector/UI attachment lock poisoned".to_owned())?;
        if attached.is_some() {
            return Err("Credential selector/UI consumer was attached more than once".to_owned());
        }
        *attached = Some(consumer);
        Ok(())
    }

    fn consumer(&self) -> Result<Arc<dyn CredentialUiConsumer>, String> {
        self.consumer
            .lock()
            .map_err(|_| "Credential selector/UI attachment lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| "Credential selector/UI consumer is not attached".to_owned())
    }
}

impl ServiceInner {
    fn runtime(&self) -> MutexGuard<'_, RuntimeState> {
        self.runtime
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Binding lifecycle belongs to AMS/ActiveServices. `RemoteCredentialService` delegates these
    /// direct ServiceConnector transitions without an explicit `clearCallingIdentity()` at the
    /// call site; the real resolver retains its own Handler/AMS authority boundary.
    fn cancel_connection(&self, connection_token: u64) {
        self.resolver.cancel_connect(connection_token);
    }

    fn release_connection(
        &self,
        connection_token: u64,
        component: &str,
        user_id: i32,
        idle_timeout_millis: u64,
    ) {
        self.resolver
            .release(connection_token, component, user_id, idle_timeout_millis);
    }

    fn install_client(
        self: &Arc<Self>,
        session_id: u64,
        callback: &Strong<dyn INativeCredentialCallback>,
        requires_live_session: bool,
    ) -> Result<(), String> {
        let mut binder = callback.as_binder();
        let death_recipient = if binder.is_remote() {
            let weak = Arc::downgrade(self);
            let mut recipient = DeathRecipient::new(move || {
                if let Some(inner) = weak.upgrade() {
                    inner.post_cancel_session(session_id, true);
                }
            });
            binder
                .link_to_death(&mut recipient)
                .map_err(|error| format!("Credential callback linkToDeath failed: {error:?}"))?;
            Some(recipient)
        } else {
            None
        };
        self.runtime().clients.insert(
            session_id,
            ClientRegistration {
                callback: callback.clone(),
                binder,
                death_recipient,
            },
        );
        let callback_alive = {
            let mut runtime = self.runtime();
            runtime
                .clients
                .get_mut(&session_id)
                .map(|client| client.binder.ping_binder().is_ok())
                .unwrap_or(false)
        };
        let session_alive = !requires_live_session || self.authority.has_session(session_id);
        if !callback_alive || !session_alive {
            // Close the link-to-death/install race: death can be delivered after linking but
            // before the registration becomes visible to the recipient. A User stop can likewise
            // remove a just-created authority session before its client transport is installed.
            self.cancel_session(session_id, true);
            return Err(if callback_alive {
                "Credential session ended during client registration".to_owned()
            } else {
                "Credential callback died during registration".to_owned()
            });
        }
        Ok(())
    }

    /// `RemoteCredentialService.postAsync()` first enters its existing main/job Handler before it
    /// starts a bind. Keep the Binder entry thread out of that component lifecycle by enqueueing a
    /// typed owner event on the injected system_server main Looper.
    fn post_start_provider(self: &Arc<Self>, call: ProviderCall) {
        let session_id = call.request.sessionId as u64;
        let weak = Arc::downgrade(self);
        if self
            .scheduler
            .schedule(
                0,
                Box::new(move || {
                    if let Some(inner) = weak.upgrade() {
                        inner.start_provider(call);
                    }
                }),
            )
            .is_err()
        {
            // A rejected process-main queue means system_server is stopping. The reserved
            // authority session must not survive with no possible provider dispatch.
            self.cancel_session(session_id, true);
        }
    }

    fn start_provider(self: &Arc<Self>, call: ProviderCall) {
        let session_id = call.request.sessionId as u64;
        let component = call.component_name.clone();
        let user_id = call.user_id;
        let key = (session_id, component.clone());

        // User-stop removes the authority session before queuing owner-thread resource cleanup.
        // A start event which was already on the process-main queue after that edge must not begin
        // a new ServiceConnector bind just because its client transport has not yet been dropped.
        if !self.authority.has_session(session_id) {
            return;
        }

        // Reserve the attempt before allocating a timeout or starting an AMS bind. User-stop and
        // client-death cancellation remove this placeholder, which makes a late execute path a
        // no-op instead of creating an unowned ServiceConnector request.
        let reserved = {
            let mut runtime = self.runtime();
            if !runtime.clients.contains_key(&session_id) || runtime.attempts.contains_key(&key) {
                false
            } else {
                runtime.attempts.insert(
                    key.clone(),
                    ProviderAttempt {
                        user_id,
                        connection_started: false,
                        connection_token: None,
                        connection_finished: false,
                        endpoint: None,
                        death_recipient: None,
                        remote_cancellation: None,
                        timeout_token: None,
                    },
                );
                true
            }
        };
        if !reserved {
            return;
        }

        // Close the remaining cross-dispatcher stop race without taking the authority and
        // transport locks together. The lifecycle cleanup owns the client/UI teardown; this only
        // removes the not-yet-bound placeholder so no stopped user reaches AMS.
        if !self.authority.has_session(session_id) {
            let _ = self.take_attempt(session_id, &component);
            return;
        }

        let weak = Arc::downgrade(self);
        let timeout_component = component.clone();
        let timeout_token = match self.scheduler.schedule(
            PROVIDER_REQUEST_TIMEOUT_MILLIS,
            Box::new(move || {
                if let Some(inner) = weak.upgrade() {
                    inner.provider_timeout(session_id, &timeout_component);
                }
            }),
        ) {
            Ok(token) => token,
            Err(_) => {
                self.cancel_session(session_id, true);
                return;
            }
        };

        let timeout_retained = {
            let mut runtime = self.runtime();
            if let Some(attempt) = runtime.attempts.get_mut(&key) {
                attempt.timeout_token = Some(timeout_token);
                true
            } else {
                false
            }
        };
        if !timeout_retained {
            self.scheduler.cancel(timeout_token);
            return;
        }

        // Mark this before entering the resolver. If cancellation wins after this point, it
        // leaves a one-shot marker that the callback or returned token consumes below.
        let connect_started = {
            let mut runtime = self.runtime();
            if let Some(attempt) = runtime.attempts.get_mut(&key) {
                attempt.connection_started = true;
                true
            } else {
                false
            }
        };
        if !connect_started {
            return;
        }

        let weak = Arc::downgrade(self);
        let connection_component = component.clone();
        let connection = self.resolver.connect(
            USER_PROVIDER_SERVICE_ACTION,
            &component,
            user_id,
            0,
            Box::new(move |connection_token, endpoint| {
                if let Some(inner) = weak.upgrade() {
                    inner.provider_connected(call, connection_token, endpoint);
                }
            }),
        );
        let connection_token = match connection {
            Ok(token) => token,
            Err(_) => {
                // No resolver token exists on this path, so a concurrent cancellation must not
                // leave a deferred-cleanup marker behind.
                self.runtime().late_connection_cancellations.remove(&key);
                self.post_provider_failed(session_id, component, true);
                return;
            }
        };
        let (retained, token_mismatch, cancel_unresolved_connection) = {
            let mut runtime = self.runtime();
            if let Some(attempt) = runtime
                .attempts
                .get_mut(&(session_id, connection_component))
            {
                match attempt.connection_token {
                    Some(callback_token) if callback_token != connection_token => {
                        (false, true, false)
                    }
                    Some(_) => (true, false, false),
                    None => {
                        attempt.connection_token = Some(connection_token);
                        (true, false, false)
                    }
                }
            } else {
                (
                    false,
                    false,
                    runtime.late_connection_cancellations.remove(&key),
                )
            }
        };
        if !retained {
            if cancel_unresolved_connection || token_mismatch {
                // The resolver contract requires the callback and return path to report the
                // same token. If a broken adapter reports a second token, it never became the
                // retained attempt, so cancel it before failing the request instead of leaking
                // an unowned ServiceConnector bind.
                self.cancel_connection(connection_token);
            }
            if token_mismatch {
                self.post_provider_failed(session_id, component, true);
            }
        }
    }

    fn provider_connected(
        self: &Arc<Self>,
        call: ProviderCall,
        connection_token: u64,
        endpoint: Result<Strong<dyn INativeCredentialProvider>, String>,
    ) {
        let session_id = call.request.sessionId as u64;
        let component = call.component_name.clone();
        let (retained, token_mismatch) = {
            let mut runtime = self.runtime();
            if let Some(attempt) = runtime.attempts.get_mut(&(session_id, component.clone())) {
                match attempt.connection_token {
                    Some(returned_token) if returned_token != connection_token => (false, true),
                    Some(_) => {
                        attempt.connection_finished = true;
                        (true, false)
                    }
                    None => {
                        attempt.connection_token = Some(connection_token);
                        attempt.connection_finished = true;
                        (true, false)
                    }
                }
            } else {
                // A cancel-before-token race is resolved by this callback's explicit release;
                // disarm the return-path cancellation so the ServiceConnector is cleaned once.
                runtime
                    .late_connection_cancellations
                    .remove(&(session_id, component.clone()));
                (false, false)
            }
        };
        if !retained {
            self.release_connection(connection_token, &component, call.user_id, 0);
            if token_mismatch {
                self.post_provider_failed(session_id, component, true);
            }
            return;
        }
        let endpoint = match endpoint {
            Ok(endpoint) => endpoint,
            Err(_) => {
                self.post_provider_failed(session_id, component, true);
                return;
            }
        };
        if !self
            .runtime()
            .attempts
            .contains_key(&(session_id, component.clone()))
        {
            self.release_connection(connection_token, &component, call.user_id, 0);
            return;
        }
        let mut endpoint_binder = endpoint.as_binder();
        let mut death_recipient = if endpoint_binder.is_remote() {
            let weak = Arc::downgrade(self);
            let death_component = component.clone();
            let mut recipient = DeathRecipient::new(move || {
                if let Some(inner) = weak.upgrade() {
                    inner.post_provider_failed(session_id, death_component.clone(), true);
                }
            });
            if endpoint_binder.link_to_death(&mut recipient).is_err() {
                self.post_provider_failed(session_id, component, true);
                return;
            }
            Some(recipient)
        } else {
            None
        };
        let mut endpoint_for_ping = endpoint_binder.clone();
        let installed = {
            let mut runtime = self.runtime();
            if let Some(attempt) = runtime.attempts.get_mut(&(session_id, component.clone())) {
                attempt.endpoint = Some(endpoint_binder.clone());
                attempt.death_recipient = death_recipient.take();
                true
            } else {
                false
            }
        };
        if !installed {
            if let Some(mut recipient) = death_recipient {
                let _ = endpoint_binder.unlink_to_death(&mut recipient);
            }
            self.release_connection(connection_token, &component, call.user_id, 0);
            return;
        }
        if endpoint_for_ping.ping_binder().is_err() {
            self.post_provider_failed(session_id, component, true);
            return;
        }

        let callback = BnNativeCredentialProviderCallback::new_binder(
            ProviderCallbackTransport {
                inner: Arc::downgrade(self),
                session_id,
                component_name: component.clone(),
                provider_uid: call.provider_uid,
            },
            BinderFeatures::default(),
        );
        let _identity = BinderCallingIdentity::clear();
        let result = match call.request.operation {
            OPERATION_GET | OPERATION_PREPARE_GET => {
                endpoint.r#onBeginGetCredential(&call.request, &callback)
            }
            OPERATION_CREATE => endpoint.r#onBeginCreateCredential(&call.request, &callback),
            OPERATION_CLEAR => endpoint.r#onClearCredentialState(&call.request, &callback),
            _ => Err(StatusCode::BAD_VALUE.into()),
        };
        if let Err(error) = result {
            self.post_provider_failed(
                session_id,
                component,
                error.transaction_error() == StatusCode::DEAD_OBJECT,
            );
        }
    }

    fn set_provider_cancellation(
        self: &Arc<Self>,
        session_id: u64,
        component: &str,
        cancellation: &Strong<dyn INativeCredentialCancellation>,
    ) {
        let id = self.next_cancellation_id.fetch_add(1, Ordering::Relaxed);
        let mut binder = cancellation.as_binder();
        let mut death_recipient = if binder.is_remote() {
            let weak = Arc::downgrade(self);
            let component_for_death = component.to_owned();
            let mut recipient = DeathRecipient::new(move || {
                if let Some(inner) = weak.upgrade() {
                    inner.drop_provider_cancellation(session_id, &component_for_death, id);
                }
            });
            if binder.link_to_death(&mut recipient).is_err() {
                return;
            }
            Some(recipient)
        } else {
            None
        };
        let installed = {
            let mut runtime = self.runtime();
            if let Some(attempt) = runtime
                .attempts
                .get_mut(&(session_id, component.to_owned()))
            {
                if let Some(mut previous) = attempt.remote_cancellation.take() {
                    if let Some(mut recipient) = previous.death_recipient.take() {
                        let _ = previous.binder.unlink_to_death(&mut recipient);
                    }
                }
                attempt.remote_cancellation = Some(RemoteCancellation {
                    id,
                    service: cancellation.clone(),
                    binder: binder.clone(),
                    death_recipient: death_recipient.take(),
                });
                true
            } else {
                false
            }
        };
        if installed {
            // Just as with endpoint and client registrations, close link/install death races.
            // Losing the cancellation transport does not fail a still-live provider request; it
            // only removes a stale cancellation capability, while the ordinary response timeout
            // remains responsible for the request outcome.
            if binder.ping_binder().is_err() {
                self.drop_provider_cancellation(session_id, component, id);
            }
            return;
        }
        if let Some(mut recipient) = death_recipient {
            let _ = binder.unlink_to_death(&mut recipient);
        }
        // The request was already canceled/timed out before the provider supplied its transport.
        let _ = cancellation.r#cancel();
    }

    fn drop_provider_cancellation(&self, session_id: u64, component: &str, id: u64) {
        let mut runtime = self.runtime();
        let Some(attempt) = runtime
            .attempts
            .get_mut(&(session_id, component.to_owned()))
        else {
            return;
        };
        if attempt
            .remote_cancellation
            .as_ref()
            .map(|cancellation| cancellation.id)
            == Some(id)
        {
            // The death callback owns the already-fired link. Dropping its recipient here is
            // sufficient and avoids unlinking from inside the death callback itself.
            attempt.remote_cancellation.take();
        }
    }

    fn provider_response(
        self: &Arc<Self>,
        session_id: u64,
        component: &str,
        response: &NativeCredentialProviderResponse,
    ) {
        if self.take_attempt(session_id, component).is_none() {
            return;
        }
        let action = self
            .authority
            .provider_response(session_id, component, response);
        self.dispatch_action(session_id, action);
    }

    /// `RemoteCredentialService.whenComplete` posts every completion to `Handler.getMain()`.
    /// Provider Binder callbacks and death recipients therefore enqueue typed events on the
    /// injected process-main Looper instead of mutating the request state on Binder threads.
    fn post_provider_response(
        self: &Arc<Self>,
        session_id: u64,
        component: String,
        response: NativeCredentialProviderResponse,
    ) {
        let weak = Arc::downgrade(self);
        if self
            .scheduler
            .schedule(
                0,
                Box::new(move || {
                    if let Some(inner) = weak.upgrade() {
                        inner.provider_response(session_id, &component, &response);
                    }
                }),
            )
            .is_err()
        {
            // A rejected process-main queue means system_server is shutting down. Release all
            // provider/client Binder resources synchronously; never leave a pending authority.
            self.cancel_session(session_id, true);
        }
    }

    fn post_provider_failed(
        self: &Arc<Self>,
        session_id: u64,
        component: String,
        service_died: bool,
    ) {
        let weak = Arc::downgrade(self);
        if self
            .scheduler
            .schedule(
                0,
                Box::new(move || {
                    if let Some(inner) = weak.upgrade() {
                        inner.provider_failed(session_id, &component, service_died);
                    }
                }),
            )
            .is_err()
        {
            self.cancel_session(session_id, true);
        }
    }

    fn post_cancel_session(self: &Arc<Self>, session_id: u64, propagate_to_providers: bool) {
        let weak = Arc::downgrade(self);
        if self
            .scheduler
            .schedule(
                0,
                Box::new(move || {
                    if let Some(inner) = weak.upgrade() {
                        inner.cancel_session(session_id, propagate_to_providers);
                    }
                }),
            )
            .is_err()
        {
            self.cancel_session(session_id, propagate_to_providers);
        }
    }

    /// User lifecycle callbacks can arrive on the User/AMS dispatcher rather than the Credential
    /// owner Looper. They synchronously remove authority state first, then use this typed
    /// process-main event for all provider/client/selector release. A direct fallback is legal
    /// only after the injected Looper has rejected work during system_server teardown, when no
    /// Credential owner thread remains to consume it.
    fn post_cancel_stopped_session(
        self: &Arc<Self>,
        session_id: u64,
        canceled: crate::CanceledSession,
    ) {
        let fallback = canceled.clone();
        let weak = Arc::downgrade(self);
        if self
            .scheduler
            .schedule(
                0,
                Box::new(move || {
                    if let Some(inner) = weak.upgrade() {
                        inner.cancel_stopped_session(session_id, canceled);
                    }
                }),
            )
            .is_err()
        {
            self.cancel_stopped_session(session_id, fallback);
        }
    }

    fn post_ui_selection(
        self: &Arc<Self>,
        session_id: u64,
        provider_component: String,
        entry_type: String,
        entry_id: String,
        result: NativeCredentialUiResult,
    ) -> Result<(), String> {
        let weak = Arc::downgrade(self);
        let scheduled = self
            .scheduler
            .schedule(
                0,
                Box::new(move || {
                    if let Some(inner) = weak.upgrade() {
                        let action = inner.authority.ui_selection(
                            session_id,
                            &provider_component,
                            &entry_type,
                            &entry_id,
                            &result,
                        );
                        inner.dispatch_action(session_id, action);
                    }
                }),
            )
            .map(|_| ());
        if scheduled.is_err() {
            self.cancel_session(session_id, true);
        }
        scheduled
    }

    fn post_ui_cancellation(
        self: &Arc<Self>,
        session_id: u64,
        user_cancellation: bool,
    ) -> Result<(), String> {
        let weak = Arc::downgrade(self);
        let scheduled = self
            .scheduler
            .schedule(
                0,
                Box::new(move || {
                    if let Some(inner) = weak.upgrade() {
                        let action = inner
                            .authority
                            .ui_cancellation(session_id, user_cancellation);
                        inner.dispatch_action(session_id, action);
                    }
                }),
            )
            .map(|_| ());
        if scheduled.is_err() {
            self.cancel_session(session_id, true);
        }
        scheduled
    }

    fn post_ui_invocation_failure(self: &Arc<Self>, session_id: u64) -> Result<(), String> {
        let weak = Arc::downgrade(self);
        let scheduled = self
            .scheduler
            .schedule(
                0,
                Box::new(move || {
                    if let Some(inner) = weak.upgrade() {
                        let action = inner.authority.ui_invocation_failure(session_id);
                        inner.dispatch_action(session_id, action);
                    }
                }),
            )
            .map(|_| ());
        if scheduled.is_err() {
            self.cancel_session(session_id, true);
        }
        scheduled
    }

    fn provider_failed(self: &Arc<Self>, session_id: u64, component: &str, service_died: bool) {
        // A linked endpoint that has died must not wait for the normal five-second idle release.
        // Successful replies, cancellation, and ordinary provider errors retain the AOSP idle
        // timeout; only a dead Binder is an already-failed connection.
        if self
            .take_attempt_with_connected_idle_timeout(
                session_id,
                component,
                if service_died {
                    0
                } else {
                    PROVIDER_IDLE_UNBIND_TIMEOUT_MILLIS
                },
            )
            .is_none()
        {
            return;
        }
        let action = self
            .authority
            .provider_failed(session_id, component, service_died);
        self.dispatch_action(session_id, action);
    }

    fn provider_timeout(self: &Arc<Self>, session_id: u64, component: &str) {
        let cancellation = {
            let runtime = self.runtime();
            runtime
                .attempts
                .get(&(session_id, component.to_owned()))
                .and_then(|attempt| {
                    attempt
                        .remote_cancellation
                        .as_ref()
                        .map(|cancellation| cancellation.service.clone())
                })
        };
        if let Some(cancellation) = cancellation {
            let _ = cancellation.r#cancel();
        }
        self.provider_failed(session_id, component, false);
    }

    fn take_attempt(&self, session_id: u64, component: &str) -> Option<ProviderAttempt> {
        self.take_attempt_with_connected_idle_timeout(
            session_id,
            component,
            PROVIDER_IDLE_UNBIND_TIMEOUT_MILLIS,
        )
    }

    fn take_attempt_with_connected_idle_timeout(
        &self,
        session_id: u64,
        component: &str,
        connected_idle_timeout_millis: u64,
    ) -> Option<ProviderAttempt> {
        let mut attempt = self.detach_attempt(session_id, component)?;
        self.release_attempt(&mut attempt, component, connected_idle_timeout_millis);
        Some(attempt)
    }

    /// Removes an attempt from the live callback map before any remote Binder invocation. This is
    /// the linearization point for cancellation: a provider reply racing the cancellation signal
    /// sees no attempt and cannot deliver a result after the request has been torn down.
    fn detach_attempt(&self, session_id: u64, component: &str) -> Option<ProviderAttempt> {
        let mut runtime = self.runtime();
        let attempt = runtime
            .attempts
            .remove(&(session_id, component.to_owned()))?;
        if attempt.connection_started && attempt.connection_token.is_none() {
            // `connect()` is already in flight but has not exposed a token yet. Do not guess
            // whether it will bind or fail: its callback/return path owns the exact one-shot
            // release or cancellation once the token is known.
            runtime
                .late_connection_cancellations
                .insert((session_id, component.to_owned()));
        }
        Some(attempt)
    }

    /// Completes ServiceConnector and Binder-death release after an attempt is no longer visible
    /// to callbacks. Normal response/death handling uses the caller-selected idle release; a
    /// request cancellation invokes its remote cancellation transport before reaching here.
    fn release_attempt(
        &self,
        attempt: &mut ProviderAttempt,
        component: &str,
        connected_idle_timeout_millis: u64,
    ) {
        if let Some(timeout_token) = attempt.timeout_token.take() {
            self.scheduler.cancel(timeout_token);
        }
        let connected_endpoint = attempt.endpoint.is_some();
        if let Some(mut endpoint) = attempt.endpoint.take() {
            if let Some(mut recipient) = attempt.death_recipient.take() {
                let _ = endpoint.unlink_to_death(&mut recipient);
            }
        }
        if let Some(cancellation) = attempt.remote_cancellation.as_mut() {
            if let Some(mut recipient) = cancellation.death_recipient.take() {
                let _ = cancellation.binder.unlink_to_death(&mut recipient);
            }
        }
        if let Some(connection_token) = attempt.connection_token.take() {
            if connected_endpoint {
                self.release_connection(
                    connection_token,
                    component,
                    attempt.user_id,
                    connected_idle_timeout_millis,
                );
            } else if attempt.connection_finished {
                self.release_connection(connection_token, component, attempt.user_id, 0);
            } else {
                self.cancel_connection(connection_token);
            }
        }
    }

    /// Mirrors `RequestSession.finishSession(true)`: detach first so a racing response is stale,
    /// call the provider cancellation transport while its ServiceConnector is still valid, then
    /// release the connection and death recipients. This deliberately differs from provider-death
    /// cleanup, which has already lost the remote endpoint and must release it immediately.
    fn take_attempt_for_session_cleanup(
        &self,
        session_id: u64,
        component: &str,
        propagate_to_provider: bool,
    ) {
        let Some(mut attempt) = self.detach_attempt(session_id, component) else {
            return;
        };
        if propagate_to_provider {
            if let Some(cancellation) = attempt.remote_cancellation.as_ref() {
                let _ = cancellation.service.r#cancel();
            }
        }
        self.release_attempt(&mut attempt, component, PROVIDER_IDLE_UNBIND_TIMEOUT_MILLIS);
    }

    fn cancel_session(&self, session_id: u64, propagate_to_providers: bool) {
        let canceled = self.authority.cancel_session(session_id);
        self.cleanup_session(session_id, canceled, propagate_to_providers);
    }

    /// Releases transport state after the authority has removed a session. User-stop uses this
    /// path with an already-removed session so no completion can race ahead of its teardown.
    fn cleanup_session(
        &self,
        session_id: u64,
        canceled: Option<crate::CanceledSession>,
        propagate_to_providers: bool,
    ) {
        let keys: Vec<_> = self
            .runtime()
            .attempts
            .keys()
            .filter(|(id, _)| *id == session_id)
            .cloned()
            .collect();
        for (_, component) in keys {
            self.take_attempt_for_session_cleanup(session_id, &component, propagate_to_providers);
        }
        self.remove_client(session_id);
        if let Some(canceled) = canceled.filter(|session| session.ui_active) {
            let _identity = BinderCallingIdentity::clear();
            if let Ok(ui) = self.ui.consumer() {
                let _ = ui.cancel_ui(session_id, canceled.user_id, &canceled.calling_package);
            }
        }
    }

    fn cancel_stopped_session(&self, session_id: u64, canceled: crate::CanceledSession) {
        self.cleanup_session(session_id, Some(canceled), true);
    }

    fn remove_client(&self, session_id: u64) {
        if let Some(mut client) = self.runtime().clients.remove(&session_id) {
            if let Some(mut recipient) = client.death_recipient.take() {
                let _ = client.binder.unlink_to_death(&mut recipient);
            }
        }
    }

    fn dispatch_action(self: &Arc<Self>, session_id: u64, action: SessionAction) {
        if matches!(action, SessionAction::None) {
            return;
        }
        let callback = self
            .runtime()
            .clients
            .get(&session_id)
            .map(|client| client.callback.clone());
        let Some(callback) = callback else {
            self.cancel_session(session_id, true);
            return;
        };
        let terminal = action.is_terminal();
        // Do not clear identity around this entire dispatch. API-34 only clears at the precise
        // `RequestSession.maybeCancelUi()` activity-start boundary and at the RemoteCredentialService
        // provider invocation below; immediate Binder-thread callbacks retain their original path.
        let ui_callback = || {
            BnNativeCredentialUiCallback::new_binder(
                UiCallbackTransport {
                    inner: Arc::downgrade(self),
                    session_id,
                },
                BinderFeatures::default(),
            )
        };
        let result = match action {
            SessionAction::None => Ok(()),
            SessionAction::Ui(request) => {
                if !self.authority.set_ui_active(session_id, true) {
                    return;
                }
                let ui_callback = ui_callback();
                match self
                    .ui
                    .consumer()
                    .and_then(|ui| ui.create_pending_intent(&request, &ui_callback))
                {
                    Ok(pending_intent) => callback.r#onPendingIntent(&pending_intent),
                    Err(error) => {
                        self.authority.set_ui_active(session_id, false);
                        return self.finish_dispatch_with_error(
                            session_id,
                            &callback,
                            if request.operation == OPERATION_CREATE {
                                crate::ERROR_CREATE_UNKNOWN
                            } else {
                                crate::ERROR_GET_UNKNOWN
                            },
                            format!("Unable to instantiate selector: {error}"),
                        );
                    }
                }
            }
            SessionAction::Prepare {
                mut response,
                ui_request,
            } => {
                if let Some(request) = ui_request {
                    if !self.authority.set_ui_active(session_id, true) {
                        return;
                    }
                    let ui_callback = ui_callback();
                    match self
                        .ui
                        .consumer()
                        .and_then(|ui| ui.create_pending_intent(&request, &ui_callback))
                    {
                        Ok(pending_intent) => response.pendingIntent = Some(pending_intent),
                        Err(error) => {
                            self.authority.set_ui_active(session_id, false);
                            return self.finish_dispatch_with_error(
                                session_id,
                                &callback,
                                crate::ERROR_GET_UNKNOWN,
                                format!("Unable to instantiate selector: {error}"),
                            );
                        }
                    }
                }
                callback.r#onPrepareResponse(&response)
            }
            SessionAction::Response(response) => callback.r#onResponse(&response),
            SessionAction::Success => callback.r#onSuccess(),
            SessionAction::Error {
                error_type,
                message,
            } => callback.r#onError(&error_type, &message),
        };
        if terminal {
            self.cancel_session(session_id, false);
        } else if result.is_err() {
            self.cancel_session(session_id, true);
        }
    }

    fn finish_dispatch_with_error(
        &self,
        session_id: u64,
        callback: &Strong<dyn INativeCredentialCallback>,
        error_type: &str,
        message: String,
    ) {
        let _ = callback.r#onError(error_type, &message);
        self.cancel_session(session_id, false);
    }
}

struct ProviderCallbackTransport {
    inner: Weak<ServiceInner>,
    session_id: u64,
    component_name: String,
    provider_uid: i32,
}

struct UiCallbackTransport {
    inner: Weak<ServiceInner>,
    session_id: u64,
}

impl Interface for UiCallbackTransport {}

impl INativeCredentialUiCallback for UiCallbackTransport {
    fn r#onSelection(
        &self,
        provider_component: &str,
        entry_type: &str,
        entry_id: &str,
        result: &NativeCredentialUiResult,
    ) -> binder::Result<()> {
        if let Some(inner) = self.inner.upgrade() {
            inner
                .post_ui_selection(
                    self.session_id,
                    provider_component.to_owned(),
                    entry_type.to_owned(),
                    entry_id.to_owned(),
                    result.clone(),
                )
                .map_err(illegal_state)?;
        }
        Ok(())
    }

    fn r#onCancellation(&self, user_cancellation: bool) -> binder::Result<()> {
        if let Some(inner) = self.inner.upgrade() {
            inner
                .post_ui_cancellation(self.session_id, user_cancellation)
                .map_err(illegal_state)?;
        }
        Ok(())
    }

    fn r#onInvocationFailure(&self) -> binder::Result<()> {
        if let Some(inner) = self.inner.upgrade() {
            inner
                .post_ui_invocation_failure(self.session_id)
                .map_err(illegal_state)?;
        }
        Ok(())
    }
}

impl ProviderCallbackTransport {
    fn enforce_provider_identity(&self) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        if i32::try_from(transaction.calling_uid()).ok() != Some(self.provider_uid) {
            return Err(security(format!(
                "Credential provider callback uid {} does not match discovered uid {}",
                transaction.calling_uid(),
                self.provider_uid
            )));
        }
        Ok(())
    }
}

impl Interface for ProviderCallbackTransport {}

impl INativeCredentialProviderCallback for ProviderCallbackTransport {
    fn r#onCancellable(
        &self,
        cancellation: &Strong<dyn INativeCredentialCancellation>,
    ) -> binder::Result<()> {
        self.enforce_provider_identity()?;
        if let Some(inner) = self.inner.upgrade() {
            inner.set_provider_cancellation(self.session_id, &self.component_name, cancellation);
        } else {
            let _ = cancellation.r#cancel();
        }
        Ok(())
    }

    fn r#onResponse(&self, response: &NativeCredentialProviderResponse) -> binder::Result<()> {
        self.enforce_provider_identity()?;
        if let Some(inner) = self.inner.upgrade() {
            inner.post_provider_response(
                self.session_id,
                self.component_name.clone(),
                response.clone(),
            );
        }
        Ok(())
    }

    fn r#onError(&self, error_type: &str, message: &str) -> binder::Result<()> {
        self.enforce_provider_identity()?;
        if let Some(inner) = self.inner.upgrade() {
            inner.post_provider_response(
                self.session_id,
                self.component_name.clone(),
                NativeCredentialProviderResponse {
                    entries: Vec::new(),
                    errorType: Some(error_type.to_owned()),
                    errorMessage: Some(message.to_owned()),
                },
            );
        }
        Ok(())
    }
}

struct CancellationTransport {
    inner: Weak<ServiceInner>,
    session_id: u64,
}

impl Interface for CancellationTransport {}

impl INativeCredentialCancellation for CancellationTransport {
    fn r#cancel(&self) -> binder::Result<()> {
        if let Some(inner) = self.inner.upgrade() {
            inner.cancel_session(self.session_id, true);
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) struct NativeCredentialManagerService {
    inner: Arc<ServiceInner>,
}

impl NativeCredentialManagerService {
    pub(crate) fn new(
        authority: Arc<CredentialAuthority>,
        resolver: Arc<dyn ProviderEndpointResolver>,
        scheduler: Arc<dyn CredentialScheduler>,
        ui: Arc<CredentialUiAttachment>,
    ) -> Self {
        Self {
            inner: Arc::new(ServiceInner {
                authority,
                resolver,
                scheduler,
                ui,
                runtime: Mutex::new(RuntimeState::default()),
                next_cancellation_id: AtomicU64::new(1),
            }),
        }
    }

    pub(crate) fn as_binder(&self) -> Strong<dyn INativeCredentialManager> {
        BnNativeCredentialManager::new_binder(self.clone(), BinderFeatures::default())
    }

    pub(crate) fn on_user_unlocking(&self, user_id: i32) -> Result<(), String> {
        self.inner.authority.on_user_unlocking(user_id)
    }

    pub(crate) fn on_user_stopped(&self, user_id: i32) {
        for (session_id, canceled) in self.inner.authority.on_user_stopped(user_id) {
            self.inner.post_cancel_stopped_session(session_id, canceled);
        }
    }

    /// Package lifecycle owner calls this after removing its authoritative package record. The
    /// Credential authority derives exact matching components from its configured-user cache; it
    /// clears only those settings and fails only their outstanding attempts.
    pub(crate) fn on_package_removed(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> Result<(), String> {
        let affected = self
            .inner
            .authority
            .on_package_removed(user_id, package_name)?;
        for (session_id, component) in affected {
            // Package callbacks are not a RemoteCredentialService completion context. Re-enter
            // the API-34 process-main Handler before changing ProviderSession/RequestSession
            // state, exactly as provider death and asynchronous bind failure do.
            self.inner.post_provider_failed(session_id, component, true);
        }
        Ok(())
    }

    fn transaction(&self) -> BinderTransactionContext {
        BinderTransactionContext::capture()
    }

    fn execute(
        &self,
        expected_operation: i32,
        request: &NativeCredentialRequest,
        callback: &Strong<dyn INativeCredentialCallback>,
        calling_package: &str,
    ) -> binder::Result<Strong<dyn INativeCredentialCancellation>> {
        if request.operation != expected_operation {
            return Err(illegal_argument(
                "request operation does not match Binder method",
            ));
        }
        let transaction = self.transaction();
        let begin = self
            .inner
            .authority
            .begin_session(
                request,
                calling_package,
                binder_uid(&transaction)?,
                transaction.calling_pid(),
            )
            .map_err(authority_status)?;
        let cancellation = BnNativeCredentialCancellation::new_binder(
            CancellationTransport {
                inner: Arc::downgrade(&self.inner),
                session_id: begin.session_id,
            },
            BinderFeatures::default(),
        );
        let requires_live_session = !begin.action.is_terminal();
        // Immediate failures still use the supplied callback exactly once. If the callback is
        // already dead, unwind the authority session before returning the Binder error.
        if let Err(error) =
            self.inner
                .install_client(begin.session_id, callback, requires_live_session)
        {
            // `linkToDeath()` can fail before the registration is visible in RuntimeState. The
            // request has already been committed by the authority, so always unwind it here;
            // otherwise a dead client leaves an unreachable RequestSession and its provider
            // resources behind. `install_client` may already have performed this cleanup for a
            // later install/ping race, which is deliberately idempotent.
            self.inner.cancel_session(begin.session_id, true);
            return Err(illegal_state(error));
        }
        self.inner.dispatch_action(begin.session_id, begin.action);
        for call in begin.provider_calls {
            self.inner.post_start_provider(call);
        }
        Ok(cancellation)
    }

    fn enforce_calling_package(&self, package_name: &str) -> binder::Result<(i32, i32)> {
        let transaction = self.transaction();
        let uid = binder_uid(&transaction)?;
        let user_id = uid.div_euclid(100_000);
        let package_uid = self
            .inner
            .authority
            .environment()
            .package_uid(package_name, user_id)
            .map_err(|error| {
                security(format!(
                    "calling package lookup failed for {package_name}: {error}"
                ))
            })?;
        if package_uid != uid {
            return Err(security(format!(
                "{package_name} does not belong to uid {uid}"
            )));
        }
        Ok((uid, user_id))
    }
}

impl Interface for NativeCredentialManagerService {}

impl INativeCredentialManager for NativeCredentialManagerService {
    fn r#executeGetCredential(
        &self,
        request: &NativeCredentialRequest,
        callback: &Strong<dyn INativeCredentialCallback>,
        calling_package: &str,
    ) -> binder::Result<Strong<dyn INativeCredentialCancellation>> {
        self.execute(OPERATION_GET, request, callback, calling_package)
    }

    fn r#executePrepareGetCredential(
        &self,
        request: &NativeCredentialRequest,
        callback: &Strong<dyn INativeCredentialCallback>,
        calling_package: &str,
    ) -> binder::Result<Strong<dyn INativeCredentialCancellation>> {
        self.execute(OPERATION_PREPARE_GET, request, callback, calling_package)
    }

    fn r#executeCreateCredential(
        &self,
        request: &NativeCredentialRequest,
        callback: &Strong<dyn INativeCredentialCallback>,
        calling_package: &str,
    ) -> binder::Result<Strong<dyn INativeCredentialCancellation>> {
        self.execute(OPERATION_CREATE, request, callback, calling_package)
    }

    fn r#clearCredentialState(
        &self,
        request: &NativeCredentialRequest,
        callback: &Strong<dyn INativeCredentialCallback>,
        calling_package: &str,
    ) -> binder::Result<Strong<dyn INativeCredentialCancellation>> {
        self.execute(OPERATION_CLEAR, request, callback, calling_package)
    }

    fn r#setEnabledProviders(
        &self,
        primary_providers: &[String],
        providers: &[String],
        user_id: i32,
        callback: &Strong<dyn INativeCredentialCallback>,
    ) -> binder::Result<()> {
        let transaction = self.transaction();
        match self.inner.authority.set_enabled_providers(
            binder_uid(&transaction)?,
            transaction.calling_pid(),
            user_id,
            primary_providers,
            providers,
        ) {
            Ok(()) => {
                // ISetEnabledProvidersCallback RemoteException is logged and swallowed by the
                // Java owner. A dead settings client must not turn an already-committed Settings
                // write into a failed Binder transaction.
                let _ = callback.r#onSuccess();
                Ok(())
            }
            Err(error) if error.contains("WRITE_SECURE_SETTINGS") => {
                let _ = callback.r#onError("permission_denied", &error);
                Ok(())
            }
            Err(error) if error.contains("Failed to store setting") => {
                // API 34 falls through to onResponse after a successfully delivered settings
                // write error. Preserve that observable callback order.
                if callback.r#onError("failed_setting_store", &error).is_ok() {
                    let _ = callback.r#onSuccess();
                }
                Ok(())
            }
            Err(error) => Err(authority_status(error)),
        }
    }

    fn r#isEnabledCredentialProviderService(
        &self,
        component_name: &str,
        calling_package: &str,
    ) -> binder::Result<bool> {
        let transaction = self.transaction();
        self.inner
            .authority
            .is_enabled_provider(binder_uid(&transaction)?, calling_package, component_name)
            .map_err(authority_status)
    }

    fn r#getCredentialProviderServices(
        &self,
        user_id: i32,
        provider_filter: i32,
    ) -> binder::Result<Vec<NativeCredentialProviderInfo>> {
        let transaction = self.transaction();
        self.inner
            .authority
            .list_providers(
                binder_uid(&transaction)?,
                transaction.calling_pid(),
                user_id,
                provider_filter,
                false,
            )
            .map_err(authority_status)
    }

    fn r#getCredentialProviderServicesForTesting(
        &self,
        provider_filter: i32,
    ) -> binder::Result<Vec<NativeCredentialProviderInfo>> {
        let transaction = self.transaction();
        let calling_uid = binder_uid(&transaction)?;
        self.inner
            .authority
            .list_providers(
                calling_uid,
                transaction.calling_pid(),
                calling_uid.div_euclid(100_000),
                provider_filter,
                true,
            )
            .map_err(authority_status)
    }

    fn r#isServiceEnabled(&self) -> binder::Result<bool> {
        let _identity = BinderCallingIdentity::clear();
        self.inner
            .authority
            .is_service_enabled()
            .map_err(authority_status)
    }

    fn r#registerCredentialDescriptions(
        &self,
        descriptions: &[NativeCredentialDescription],
        calling_package: &str,
    ) -> binder::Result<()> {
        let (_, user_id) = self.enforce_calling_package(calling_package)?;
        self.inner
            .authority
            .register_descriptions(user_id, calling_package, descriptions)
            .map_err(illegal_argument)?;
        Ok(())
    }

    fn r#unregisterCredentialDescriptions(
        &self,
        descriptions: &[NativeCredentialDescription],
        calling_package: &str,
    ) -> binder::Result<()> {
        let (_, user_id) = self.enforce_calling_package(calling_package)?;
        self.inner
            .authority
            .unregister_descriptions(user_id, calling_package, descriptions)
            .map_err(illegal_argument)?;
        Ok(())
    }
}

fn security(message: String) -> Status {
    Status::new_exception_str(ExceptionCode::SECURITY, Some(message))
}

fn illegal_argument(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message.into()))
}

fn illegal_state(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}

fn authority_status(message: String) -> Status {
    if message.contains("permission")
        || message.contains("does not belong")
        || message.starts_with("calling package lookup failed")
        || message.starts_with("incoming user resolution failed")
    {
        security(message)
    } else if message.starts_with("invalid") || message.contains("must contain") {
        illegal_argument(message)
    } else {
        illegal_state(message)
    }
}

fn binder_uid(transaction: &BinderTransactionContext) -> binder::Result<i32> {
    i32::try_from(transaction.calling_uid())
        .map_err(|_| illegal_state("Binder calling UID is outside Android's signed UID range"))
}
