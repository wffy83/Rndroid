// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ZenModeHelper.SettingsObserver on its original Handler and Context resolver.
//! Registration occurs between active-default-config construction and ZenModeConditions.

use native_framework::native_content_runtime::{
    allocate_content_observer_id, ContentObserverChange, ContentObserverServiceEndpoint,
    ContentObserverTransport, ContentUri, NativeContentObserverTransport,
};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_content_settings_client::NativeZenSettingsObserverClient;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
use std::sync::{Arc, Mutex, Weak};

/// The original helper's mZenMode and setZenModeSetting side effect, not a second Zen owner.
pub(crate) trait ZenSettingEffect: Send + Sync {
    fn current_zen_mode(&self) -> i32;
    fn set_zen_mode_setting(&self, value: i32) -> Result<(), CallbackFailure>;
}

pub(crate) struct ZenSettingsObserver {
    context: NativeApplicationContext,
    settings: NativeZenSettingsObserverClient,
    uri: ContentUri,
    owner: Weak<dyn ZenSettingEffect>,
    service: Mutex<Option<Arc<dyn ContentObserverServiceEndpoint>>>,
    transport: Mutex<Option<Arc<dyn ContentObserverTransport>>>,
}

impl ZenSettingsObserver {
    /// `new SettingsObserver(mHandler)` only allocates the ContentObserver/URI. `observe`
    /// below performs the Context resolver and ContentService calls at the next Java statement.
    pub(crate) fn new(
        context: NativeApplicationContext,
        settings: NativeZenSettingsObserverClient,
        handler: &Handler,
        owner: Weak<dyn ZenSettingEffect>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let uri = settings.zen_mode_uri().map_err(CallbackFailure::new)?;
        let observer = Arc::new(Self {
            context,
            settings,
            uri,
            owner,
            service: Mutex::new(None),
            transport: Mutex::new(None),
        });
        let weak = Arc::downgrade(&observer);
        let transport = NativeContentObserverTransport::new_fallible_handler(
            allocate_content_observer_id(),
            HandlerExecutor::new(handler),
            Arc::new(move |change: ContentObserverChange| {
                let observer = weak.upgrade().ok_or_else(|| CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::BrokenPipe,
                        "Zen SettingsObserver released before callback")))?;
                for uri in &change.uris {
                    observer.update(Some(uri))?;
                }
                Ok(())
            }),
        ).map_err(CallbackFailure::new)?;
        *observer.transport.lock().unwrap_or_else(|e| e.into_inner()) = Some(transport);
        Ok(observer)
    }

    /// `observe()` registers with notifyForDescendants=false for this Context resolver's
    /// default user, then immediately calls update(null), which performs no Settings read.
    pub(crate) fn observe(&self) -> Result<(), CallbackFailure> {
        let resolver = self.context.content_resolver().map_err(|message|
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message)))?;
        let service = native_framework::native_content_adapter::framework_content_service()
            .map_err(CallbackFailure::new)?;
        *self.service.lock().unwrap_or_else(|e| e.into_inner()) = Some(service.clone());
        let transport = self.transport.lock().unwrap_or_else(|e| e.into_inner())
            .as_ref().expect("constructed Zen observer transport").clone();
        self.settings.register(&resolver, &service, transport,
            self.context.user_id() as i32,
            self.context.application_target_sdk().map_err(|message|
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message)))?,
        ).map_err(CallbackFailure::new)?;
        self.update(None)
    }

    fn update(&self, uri: Option<&ContentUri>) -> Result<(), CallbackFailure> {
        if uri != Some(&self.uri) { return Ok(()); }
        let owner = self.owner.upgrade().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::BrokenPipe,
                "ZenModeHelper released before SettingsObserver update")))?;
        let zen = owner.current_zen_mode();
        if zen != self.settings.zen_mode_setting()? {
            owner.set_zen_mode_setting(zen)?;
        }
        Ok(())
    }
}
