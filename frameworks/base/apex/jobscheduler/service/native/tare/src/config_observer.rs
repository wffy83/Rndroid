// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! InternalResourceService.ConfigObserver on its original TARE Handler and shared Settings owner.

#[cfg(target_os = "android")]
use native_framework::native_content_settings_client;

use crate::native_tare_service::{handler_thread::TareHandlerThread, InternalResourceService, Result};
use native_framework::native_content_runtime::{allocate_content_observer_id, ContentObserverRegistration,
    ContentObserverServiceEndpoint, ContentObserverTransport, NativeContentObserverTransport,
    NativeContentResolver};
use native_content_settings_client::NativeTareSettingsClient;
use native_framework::native_context_impl::NativeApplicationContext;
use native_device_config_read::{NativeDeviceConfigListenerRegistration,
    NativeDeviceConfigProperties};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
use std::sync::{Arc, Mutex};

pub struct PhaseSources {
    pub device_config: SystemServerDeviceConfig,
    pub settings: NativeTareSettingsClient,
    pub content_service: Arc<dyn ContentObserverServiceEndpoint>,
    pub target_sdk: i32,
}

pub(crate) struct ConfigObserver {
    pub handler: Handler,
    pub resolver: NativeContentResolver,
    sources: PhaseSources,
    listener: Mutex<Option<NativeDeviceConfigListenerRegistration>>,
    observers: Mutex<Vec<ContentObserverRegistration>>,
    pub enable_tip3: std::sync::atomic::AtomicBool,
}

impl ConfigObserver {
    pub fn new(handler: Handler, context: &NativeApplicationContext,
        sources: PhaseSources) -> Result<Arc<Self>> {
        // ConfigObserver(Context) captures exactly this Context's resolver at construction.
        Ok(Arc::new(Self { handler, resolver: context.content_resolver()?, sources,
            listener: Mutex::new(None), observers: Mutex::new(Vec::new()),
            enable_tip3: std::sync::atomic::AtomicBool::new(true) }))
    }

    pub fn start(self: &Arc<Self>, owner: Arc<InternalResourceService>) -> Result<()> {
        // DeviceConfig listener first, on TareHandlerThread.getExecutor rather than another
        // worker. The static DeviceConfig table retains the callback after this call.
        let executor = TareHandlerThread::get_executor()?
            .ok_or("NullPointerException: TareHandlerThread.getExecutor()")?;
        let callback_owner = owner.clone();
        let listener = self.sources.device_config.register_handler_namespace_listener(
            "tare", executor, Arc::new(move |properties| {
                callback_owner.on_tare_properties_changed(properties)
                    .map_err(CallbackFailure::from_boxed)
            }))?;
        *self.listener.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(listener);

        // One ContentObserver Binder identity is registered at three Global URIs, in the
        // original order. Each successful registration remains held if the next one fails.
        let callback_owner = owner.clone();
        let observer = NativeContentObserverTransport::new_fallible_handler(
            allocate_content_observer_id(), HandlerExecutor::new(&self.handler),
            Arc::new(move |change| {
                for uri in &change.uris {
                    callback_owner.on_tare_settings_changed(uri.encoded())
                        .map_err(CallbackFailure::from_boxed)?;
                }
                Ok(())
            }))?;
        let observer: Arc<dyn ContentObserverTransport> = observer;
        let service = &self.sources.content_service;
        let sdk = self.sources.target_sdk;
        for register in [
            NativeTareSettingsClient::register_enable_observer,
            NativeTareSettingsClient::register_alarm_constants_observer,
            NativeTareSettingsClient::register_job_constants_observer,
        ] {
            let registration = register(&self.sources.settings, service.clone(), observer.clone(), sdk)?;
            self.observers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(registration);
        }
        let properties = self.get_all_device_config_properties()?;
        owner.on_tare_properties_changed(properties)?;
        owner.update_tare_enabled_status()?;
        Ok(())
    }

    pub fn get_all_device_config_properties(&self) -> Result<NativeDeviceConfigProperties> {
        Ok(self.sources.device_config.read_properties("tare", &[])?)
    }

    pub fn device_config(&self) -> &SystemServerDeviceConfig { &self.sources.device_config }
    pub fn settings(&self) -> &NativeTareSettingsClient { &self.sources.settings }
}
