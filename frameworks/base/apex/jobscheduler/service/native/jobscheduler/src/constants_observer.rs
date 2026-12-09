// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! JobSchedulerService.ConstantsObserver at the original phase-500 prefix.
//! The shared DeviceConfig and TARE owners retain listeners; neither registration is rolled
//! back if a later step of start() fails.

use crate::native_job_store::service::{JobSchedulerService, ServiceError};
use crate::native_appscheduling_thread::AppSchedulingModuleThread;
use native_device_config_read::{NativeDeviceConfigListenerRegistration,
    NativeDeviceConfigProperties};
use native_device_config_system_server::SystemServerDeviceConfig;
use crate::native_tare_service::{EconomyManagerInternal,
    TareStateChangeCallback, TareStateChangeListener};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, Weak};

const NAMESPACE: &str = "job_scheduler";
const POLICY_JOB: i32 = 2 << 28;

struct TareCallback(Weak<JobSchedulerService>);
impl TareStateChangeCallback for TareCallback {
    fn on_tare_enabled_mode_changed(&self, mode: i32) -> Result<(), CallbackFailure> {
        if let Some(service) = self.0.upgrade() {
            service.on_tare_enabled_mode_changed(mode).map_err(CallbackFailure::new)
        } else {
            Ok(())
        }
    }
}

type PropertyListener = dyn Fn(NativeDeviceConfigProperties) -> Result<(), CallbackFailure>
    + Send + Sync;

/// The two registrations share this one original ConstantsObserver identity and are retained
/// across partial phase-500 failures. No callback is delivered merely by constructing it.
pub(crate) struct JobConstantsObserver {
    device_config: SystemServerDeviceConfig,
    property_listener: Arc<PropertyListener>,
    tare_listener: TareStateChangeListener,
    device_registration: Mutex<Option<NativeDeviceConfigListenerRegistration>>,
}

impl JobConstantsObserver {
    pub(crate) fn new(service: &Arc<JobSchedulerService>,
        device_config: SystemServerDeviceConfig) -> Self {
        let weak = Arc::downgrade(service);
        let property_listener: Arc<PropertyListener> = Arc::new(move |properties| {
            if let Some(service) = weak.upgrade() {
                service.on_job_properties_changed(properties).map_err(CallbackFailure::new)
            } else {
                Ok(())
            }
        });
        Self { device_config, property_listener,
            tare_listener: TareStateChangeListener::new(Arc::new(TareCallback(
                Arc::downgrade(service)))),
            device_registration: Mutex::new(None) }
    }

    pub(crate) fn start(&self, service: &Arc<JobSchedulerService>) -> Result<(), ServiceError> {
        let executor = AppSchedulingModuleThread::get_executor()
            .map_err(|error| ServiceError::Dispatch(error.to_string()))?
            .ok_or(ServiceError::Incomplete("AppSchedulingModuleThread executor"))?;
        let registration = self.device_config.register_handler_namespace_listener(
            NAMESPACE, executor, self.property_listener.clone())
            .map_err(ServiceError::Constants)?;
        let old = {
            let mut slot = self.device_registration.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut *slot, Some(registration))
        };
        drop(old);

        let economy = EconomyManagerInternal::get()
            .ok_or(ServiceError::Incomplete("EconomyManagerInternal LocalService"))?;
        economy.register_tare_state_change_listener(&self.tare_listener, POLICY_JOB)
            .map_err(ServiceError::Tare)?;
        service.on_tare_mode_initialized(economy.get_policy_enabled_mode(POLICY_JOB))?;
        let properties = self.device_config.read_properties(NAMESPACE, &[])
            .map_err(ServiceError::Constants)?;
        service.on_job_properties_changed(properties)
    }
}
