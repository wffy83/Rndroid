// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BiometricService.InvalidationTracker; pending membership belongs to
//! this one request, not to another sensor registry or readiness coordinator.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::biometric_service::service::{BiometricService, is_at_least_strength};
use binder::{BinderFeatures, Interface, Strong};
use native_framework::{native_biometric_interfaces::{CallFailure,
        invalidation_callback::{IInvalidationCallback, BnInvalidationCallback}},
    native_handler_runtime::CallbackFailure, native_log_output as log, native_throwable_sdk};
use native_monitor_client::Monitor;
use std::{collections::BTreeSet, sync::{Arc, Mutex}};

pub(in crate::biometric_service) struct InvalidationTracker {
    client: Option<Strong<dyn IInvalidationCallback>>,
    monitor: Monitor, pending: Mutex<BTreeSet<i32>>,
}
impl InvalidationTracker {
    pub(in crate::biometric_service) fn start(service: &BiometricService, user: i32, from_sensor: i32,
        client: Option<Strong<dyn IInvalidationCallback>>) -> Result<(), CallbackFailure> {
        let tracker = Arc::new(Self { client, monitor: Monitor::new(), pending: Mutex::new(BTreeSet::new()) });
        // Iteration retains the service's real ArrayList fail-fast/partial-state
        // semantics, rather than copying sensors before the remote calls.
        service.for_each_sensor(|sensor| {
            if sensor.id == from_sensor || !is_at_least_strength(sensor.oem_strength, 0x000f)? { return Ok(()); }
            let package = service.context.op_package_name().map_err(
                native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
            match sensor.implementation.has_enrolled_templates(user,
                Some(&package.to_utf16_vec())) {
                Ok(false) => return Ok(()),
                Ok(true) => {},
                Err(error) if error.remote_exception =>
                    crate::native_biometric_sensors::log_remote("BiometricService", "Remote Exception", &error.original)?,
                Err(error) => return Err(error.original),
            }
            write(3, &format!("Requesting authenticatorId invalidation for sensor: {}", sensor.id))?;
            {
                let _monitor = tracker.monitor.enter();
                tracker.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(sensor.id);
            }
            // The accepted child Binder holds the same tracker. The tracker never
            // stores its child Binder strongly, so last callback retirement is finite.
            let callback = BnInvalidationCallback::new_binder(SensorCompleted {
                tracker: Arc::clone(&tracker), sensor: sensor.id }, BinderFeatures::default());
            match sensor.implementation.invalidate_authenticator_id(user, Some(callback)) {
                Ok(()) => Ok(()),
                Err(error) if error.remote_exception => {
                    // Original leaves the sensor pending after this caught failure.
                    write_remote(3, "RemoteException", &error.original)
                }
                Err(error) => Err(error.original),
            }
        })?;
        let _monitor = tracker.monitor.enter();
        let empty = tracker.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty();
        if empty {
            write(3, "No sensors require invalidation")?;
            tracker.notify_client()?;
        }
        Ok(())
    }
    fn invalidated(&self, sensor: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let remaining = {
            let mut pending = self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            pending.remove(&sensor); pending.len()
        };
        write(3, &format!("Sensor {sensor} invalidated, remaining size: {remaining}"))?;
        if remaining == 0 { self.notify_client()?; }
        Ok(())
    }
    fn notify_client(&self) -> Result<(), CallbackFailure> {
        let client = self.client.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match client.on_completed() {
            Ok(()) => Ok(()),
            Err(error) if error.remote_exception =>
                crate::native_biometric_sensors::log_remote("BiometricService", "Remote Exception", &error.original),
            Err(error) => Err(error.original),
        }
    }
}
struct SensorCompleted { tracker: Arc<InvalidationTracker>, sensor: i32 }
impl Interface for SensorCompleted {}
impl IInvalidationCallback for SensorCompleted {
    fn on_completed(&self) -> Result<(), CallFailure> {
        self.tracker.invalidated(self.sensor).map_err(CallFailure::local)
    }
}
fn write(priority: i32, message: &str) -> Result<(), CallbackFailure> {
    crate::biometric_service::log(priority, "BiometricService", message)
}
fn write_remote(priority: i32, message: &str, original: &CallbackFailure) -> Result<(), CallbackFailure> {
    let readout = native_throwable_sdk::borrowed_readout(original).ok_or_else(|| original.clone())?;
    unsafe { log::write_exception_utf16(log::SYSTEM, priority,
        &"BiometricService".to_utf16_vec(),
        &message.to_utf16_vec(), readout) }.map(|_| ())
        .map_err(log::LogPrintFailure::into_callback_failure)
}
