// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/vr/SettingsObserver.java
// Copyright (C) 2016 The Android Open Source Project

//! OverrideValidatorImpl.SettingsObserver: no initial replay and a new caller-Looper Handler.
use super::CompatAuthority;
use native_framework::native_content_runtime::{allocate_content_observer_id, ContentObserverChange,
    ContentObserverRegistration, ContentObserverServiceEndpoint, NativeContentObserverTransport};
use native_framework::native_content_settings_client::NativeCompatSettingsClient;
use native_framework::native_handler_runtime::{Handler, HandlerExecutor};
use std::sync::Arc;

impl CompatAuthority {
    /// Called only at the original AMS.retrieveSettings -> PlatformCompat registration point.
    pub fn register_content_observer(self: &Arc<Self>, settings: NativeCompatSettingsClient,
        service: Arc<dyn ContentObserverServiceEndpoint>, caller_handler: &Handler, target_sdk: i32,
    ) -> Result<(), String> {
        let handler = caller_handler.create_handler(false, false);
        let owner = Arc::downgrade(self);
        let reads = settings.clone();
        let observer = NativeContentObserverTransport::new(allocate_content_observer_id(),
            Some(Arc::new(HandlerExecutor::new(&handler))),
            Arc::new(move |_change: ContentObserverChange| {
                let Some(owner) = owner.upgrade() else { return; };
                let value = reads.force_non_debuggable_final_build()
                    .unwrap_or_else(|error| panic!("OverrideValidator SettingsObserver: {error}"));
                owner.set_force_non_debuggable_final_build(value);
            })).map_err(|error| error.to_string())?;
        if let Some(token) = settings.register_observer(service, observer, target_sdk)? {
            // Each original call creates another observer; do not replace/deduplicate it.
            self.settings_observers.lock().push(token);
        }
        Ok(())
    }
}

pub(super) type SettingsObservers = Vec<ContentObserverRegistration>;
