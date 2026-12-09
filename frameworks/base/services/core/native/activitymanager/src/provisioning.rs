// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AMS.watchDeviceProvisioning: original main-Looper observer and one-way property latch.
use native_framework::native_content_runtime::{allocate_content_observer_id, ContentObserverChange,
    ContentObserverRegistration, ContentObserverServiceEndpoint, NativeContentObserverTransport};
use crate::native_activity_manager_runtime::NativeActivityManagerSettingsClient;
use native_framework::native_handler_runtime::{Handler, HandlerExecutor};
use std::sync::{Arc, Mutex};

const PROPERTY: &str = "persist.sys.device_provisioned";

pub(super) struct DeviceProvisioningWatch {
    settings: NativeActivityManagerSettingsClient,
    service: Arc<dyn ContentObserverServiceEndpoint>,
    main_handler: Handler,
    target_sdk: i32,
    registration: Arc<Mutex<Option<ContentObserverRegistration>>>,
}
impl DeviceProvisioningWatch {
    pub(super) fn new(settings: NativeActivityManagerSettingsClient,
        service: Arc<dyn ContentObserverServiceEndpoint>, main_handler: &Handler, target_sdk: i32,
    ) -> Self {
        Self { settings, service, main_handler: main_handler.clone(), target_sdk,
            registration: Arc::new(Mutex::new(None)) }
    }
    pub(super) fn watch(&self) -> Result<(), String> {
        if self.settings.device_provisioned()? {
            return native_framework::native_system_properties_values_owner::SystemProperties::set_str(PROPERTY, "1").map_err(|error| error.to_string());
        }
        // API-34 creates a distinct synchronous Handler on Looper.getMainLooper here.
        let handler = self.main_handler.create_handler(false, false);
        let settings = self.settings.clone();
        let registration = Arc::downgrade(&self.registration);
        let observer = NativeContentObserverTransport::new(allocate_content_observer_id(),
            Some(Arc::new(HandlerExecutor::new(&handler))),
            Arc::new(move |_change: ContentObserverChange| {
                let result = (|| -> Result<(), String> {
                    if settings.device_provisioned()? {
                        native_framework::native_system_properties_values_owner::SystemProperties::set_str(PROPERTY, "1").map_err(|error| error.to_string())?;
                        let token = registration.upgrade().and_then(|slot| slot.lock().unwrap().take());
                        if let Some(token) = token { token.unregister().map_err(|error| error.to_string())?; }
                    }
                    Ok(())
                })();
                // Original onChange does not catch Settings/property exceptions. Never convert
                // them into a provisioned state or an acknowledged callback.
                if let Err(error) = result { panic!("AMS provisioning observer: {error}"); }
            })).map_err(|error| error.to_string())?;
        let token = self.settings.register_device_provisioned_observer(
            self.service.clone(), observer, self.target_sdk)?;
        // watch runs on SystemServer main; its queued observer cannot race this assignment.
        let previous = std::mem::replace(&mut *self.registration.lock().unwrap(), token);
        drop(previous);
        Ok(())
    }
}
