// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DropBox's original SystemService lifecycle and phase-500 registrations.

use super::NativeDropBoxManagerService;
use native_framework::native_activity_thread_runtime::{
    BroadcastDelivery, BroadcastPendingResult, NativeBroadcastReceiver,
    NativeSystemActivityThread, ReceiverRegistrationSpec,
};
use native_framework::native_content_runtime::{
    allocate_content_observer_id, ContentObserverChange, ContentObserverRegistration,
    ContentObserverServiceEndpoint, NativeContentObserverTransport,
};
use native_framework::native_handler_runtime::{Handler, HandlerExecutor};
use native_framework::native_intent::IntentFilter;
use crate::native_system_service::SystemService;
use std::sync::{Arc, Mutex};

/// Live Context-equivalent dependencies for the original DropBox lifecycle.
pub(crate) struct NativeDropBoxLifecycleDependencies {
    /// The existing system ActivityThread and main receiver dispatcher.
    pub(crate) activity_thread: Arc<NativeSystemActivityThread>,
    /// The canonical ContentService observer endpoint.
    pub(crate) content_service: Arc<dyn ContentObserverServiceEndpoint>,
    /// A synchronous Handler on the boot-calling main Looper.
    pub(crate) main_handler: Handler,
    /// The real system Context application's target SDK.
    pub(crate) target_sdk: i32,
    /// The host's non-returning uncaught native callback entry.
    pub(crate) uncaught_failure: fn(&str) -> !,
}

/// Lifecycle of the same DropBox authority published to Binder and supplied to AMS.
pub(crate) struct NativeDropBoxLifecycle {
    owner: Arc<NativeDropBoxManagerService>,
    deps: NativeDropBoxLifecycleDependencies,
    observer: Mutex<Option<ContentObserverRegistration>>,
}

impl NativeDropBoxLifecycle {
    /// Retains dependencies without registration, resource reads, filesystem I/O or a new thread.
    pub(crate) fn new(owner: Arc<NativeDropBoxManagerService>, deps: NativeDropBoxLifecycleDependencies) -> Self {
        Self { owner, deps, observer: Mutex::new(None) }
    }

    fn register_global_observer(&self) -> Result<ContentObserverRegistration, String> {
        let owner = Arc::clone(&self.owner);
        let uncaught_failure = self.deps.uncaught_failure;
        let observer = NativeContentObserverTransport::new(
            allocate_content_observer_id(),
            Some(Arc::new(HandlerExecutor::new(&self.deps.main_handler))),
            Arc::new(move |change: ContentObserverChange| {
                // ContentObserver's collection overload calls onChange(boolean)
                // once per URI, including duplicates, on this Handler turn.
                for _uri in &change.uris {
                    owner.on_storage_or_global_settings_changed()
                        .unwrap_or_else(|error| uncaught_failure(&error));
                }
            }),
        )
        .map_err(|error| format!("constructing DropBox Global observer: {error}"))?;
        self.owner.deps.settings.register_global_observer(
            Arc::clone(&self.deps.content_service), observer, self.deps.target_sdk,
        )
    }
}

struct StorageLowReceiver(Arc<NativeDropBoxManagerService>);

impl NativeBroadcastReceiver for StorageLowReceiver {
    fn on_receive(&mut self, _delivery: &BroadcastDelivery, _pending: &mut BroadcastPendingResult) -> std::result::Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        self.0.on_storage_or_global_settings_changed().map_err(Into::into)
    }
}

impl SystemService for NativeDropBoxLifecycle {
    fn name(&self) -> &'static str { "com.android.server.DropBoxManagerService" }

    fn on_start(&self) -> Result<(), String> { self.owner.publish_binder() }

    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        match phase {
            500 => {
                let mut filter = IntentFilter::default();
                filter.add_action("android.intent.action.DEVICE_STORAGE_LOW");
                let receiver = self.deps.activity_thread.broadcast_receiver(
                    Box::new(StorageLowReceiver(Arc::clone(&self.owner))),
                );
                // Context retains this dispatcher even if a later registration/resource read
                // fails. Ignore the sticky return, not the normal scheduled sticky delivery.
                let _ = receiver.register_filter(ReceiverRegistrationSpec {
                    filter, package_name: "android".to_owned(), feature_id: None,
                    receiver_id: None, required_permission: None, user_id: 0, flags: 0,
                }).map_err(|error| error.to_string())?;
                let observer = self.register_global_observer()?;
                *self.observer.lock().map_err(|_| "DropBox observer lock poisoned".to_owned())? = Some(observer);
                self.owner.on_system_services_ready()
            }
            1000 => { self.owner.on_boot_completed(); Ok(()) }
            _ => Ok(()),
        }
    }
}
