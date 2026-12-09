// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SystemServer wiring for DPMS's original Settings.Global constants observer.

use native_framework::native_content_runtime::{allocate_content_observer_id, ContentObserverChange,
    ContentObserverRegistration, ContentObserverServiceEndpoint, ContentObserverTransport,
    NativeContentObserverTransport};
use native_framework::native_content_settings_client::NativeDevicePolicyConstantsSettingsClient;
use crate::native_device_policy_service::DevicePolicyConstantsState;
use native_framework::native_handler_runtime::{Handler, HandlerExecutor};
use std::sync::{Arc, Mutex, Weak};

const URI: &str = "content://settings/global/device_policy_constants";

pub struct DevicePolicyConstantsObserver {
    settings: NativeDevicePolicyConstantsSettingsClient,
    state: Arc<DevicePolicyConstantsState>,
    registration: Mutex<Option<ContentObserverRegistration>>,
}

impl DevicePolicyConstantsObserver {
    pub fn new(settings: NativeDevicePolicyConstantsSettingsClient,
        state: Arc<DevicePolicyConstantsState>) -> Arc<Self> {
        Arc::new(Self { settings, state, registration: Mutex::new(None) })
    }

    /// AOSP registers before loading the initial constants string. The same main Handler later
    /// receives changes, and the registration remains alive for this process lifetime.
    pub fn register_and_load(self: &Arc<Self>, service: Arc<dyn ContentObserverServiceEndpoint>,
        handler: &Handler, target_sdk: i32) -> Result<(), String> {
        let mut registration = self.registration.lock()
            .map_err(|_| "DPMS constants registration lock poisoned".to_owned())?;
        if registration.is_some() { return Err("DPMS constants observer registered twice".to_owned()); }
        let weak: Weak<Self> = Arc::downgrade(self);
        let callback = Arc::new(move |change: ContentObserverChange| {
            let Some(observer) = weak.upgrade() else { return; };
            if let Err(error) = observer.on_change(change) {
                log::error!("DPMS constants observer callback failed: {error}");
            }
        });
        let observer: Arc<dyn ContentObserverTransport> = NativeContentObserverTransport::new(
            allocate_content_observer_id(), Some(Arc::new(HandlerExecutor::new(handler))),
            callback).map_err(|error| error.to_string())?;
        *registration = Some(self.settings.register_observer(service, observer, target_sdk)?
            .ok_or_else(|| "ContentService did not retain DPMS constants observer".to_owned())?);
        drop(registration);
        self.load()
    }

    fn load(&self) -> Result<(), String> {
        let value = self.settings.get_string()?;
        self.state.observe_settings(value.as_deref());
        Ok(())
    }

    fn on_change(&self, change: ContentObserverChange) -> Result<(), String> {
        if change.uris.iter().any(|uri| uri.encoded() == URI) {
            self.load()?;
            // The original next invalidates DPM Binder caches and broadcasts the change to
            // each alive user under cleared identity. Keep this a visible P1 gate until paired.
            return Err("DPMS constants cache invalidation/broadcast is unfinished".to_owned());
        }
        Ok(())
    }
}
