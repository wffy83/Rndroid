// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DeviceIdleController.Injector's reached constructor/queries, not a readiness projection.
//! Its attribution Context is distinct from SystemService.getContext and owns its own caches.

use native_framework::native_context_impl::{NativeApplicationContext, NativeContextAlarmManager,
    NativeContextPowerManager, NativeContextTelephonyManager};
use native_handler_runtime::CallbackFailure;
use native_sensor_manager_reference::SensorReference;
use native_framework::native_system_sensor_manager::ContextSensorManager;
use std::sync::Mutex;

/// Original Framework IDs supplied from the same generated internal R resource inventory.
/// Values are always read from the live Context Resources, including actual overlays.
#[derive(Clone, Copy)]
pub struct DeviceIdleResourceIds {
    /// config_enableAutoPowerModes (original onStart).
    pub enable_auto_power_modes: u32,
    /// config_autoPowerModePrefetchLocation (original constructor).
    pub prefetch_location: u32,
    /// config_autoPowerModeUseMotionSensor (original constructor).
    pub use_motion_sensor: u32,
    /// config_autoPowerModeAnyMotionSensor (original phase500 conditional query).
    pub motion_sensor: u32,
    /// config_autoPowerModePreferWristTilt (read only if the first query returned null).
    pub prefer_wrist_tilt: u32,
    /// config_autoPowerModeThresholdAngle (original phase500).
    pub threshold_angle: u32,
}
impl DeviceIdleResourceIds {
    /// Actual Soong framework-res R IDs. Selected values are still read through Context.
    pub fn framework() -> Self { crate::native_device_idle::constants::framework_ids() }
}

/// The original Injector, constructed before the DeviceIdle Handler/tracker and onStart.
pub struct NativeDeviceIdleInjector {
    context: NativeApplicationContext,
    connectivity: Mutex<Option<native_framework::native_context_impl::NativeContextConnectivityManager>>,
}

#[derive(Debug)]
struct UnimplementedConfiguredWakeUpSensor(i32);
impl std::fmt::Display for UnimplementedConfiguredWakeUpSensor {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "DeviceIdle configured wake-up sensor {} requires the original explicit wake-up query bridge", self.0)
    }
}
impl std::error::Error for UnimplementedConfiguredWakeUpSensor {}

pub(in crate::native_device_idle) fn status_failure(status: binder::Status) -> CallbackFailure {
    native_binder_death::failure::status_to_callback_failure(status)
}

pub(in crate::native_device_idle) fn resource_failure(mut error: native_system_resources_client::ResourceReadError) -> CallbackFailure {
    match error.original.take() {
        Some(original) => status_failure(binder::Status::from(binder::StatusCode::UNKNOWN_ERROR)
            .with_local_exception(original)),
        None => CallbackFailure::new(error),
    }
}

impl NativeDeviceIdleInjector {
    /// Original `new Injector(ctx)` creates this Context before entering DeviceIdle's ctor.
    pub fn new(context: &NativeApplicationContext) -> Result<Self, CallbackFailure> {
        Ok(Self { context: context.create_attribution_context(Some("DeviceIdleController"))?,
            connectivity: Mutex::new(None) })
    }

    /// This is NOT SystemService.getContext; receiver registration and AppStateTracker still
    /// use the original SystemService Context, as in DeviceIdleController.java.
    pub fn context(&self) -> &NativeApplicationContext { &self.context }

    /// Original Injector nullable lazy field. Absence is not cached here; the original
    /// Context fetcher records NOT_FOUND/retries, while a real manager is retained unchanged.
    pub(in crate::native_device_idle) fn connectivity_manager(&self)
        -> Result<Option<native_framework::native_context_impl::NativeContextConnectivityManager>, CallbackFailure> {
        if let Some(manager) = self.connectivity.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
            return Ok(Some(manager));
        }
        let manager = self.context.connectivity_manager()?;
        {
            // The temporary MutexGuard ends at this statement; the previous field value
            // ends at the surrounding scope, before returning and outside the cache lock.
            let _previous = std::mem::replace(&mut *self.connectivity.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner), manager.clone());
        }
        Ok(manager)
    }

    /// First original constructor resource read, after tracker construction/publication.
    pub fn is_location_prefetch_enabled(&self, ids: DeviceIdleResourceIds)
        -> Result<bool, CallbackFailure> {
        self.context.context_boolean_classified(ids.prefetch_location).map_err(resource_failure)
    }

    /// Second original constructor resource read.
    pub fn use_motion_sensor(&self, ids: DeviceIdleResourceIds) -> Result<bool, CallbackFailure> {
        self.context.context_boolean_classified(ids.use_motion_sensor).map_err(resource_failure)
    }

    /// Same Context cache for both DeviceIdle wake locks and the later AnyMotion constructor.
    pub fn power_manager(&self) -> Result<Option<NativeContextPowerManager>, CallbackFailure> {
        self.context.power_manager().map_err(status_failure)
    }

    /// Original first phase500 manager query.
    pub fn alarm_manager(&self) -> Result<Option<NativeContextAlarmManager>, CallbackFailure> {
        self.context.alarm_manager().map_err(status_failure)
    }

    /// This original Context cache is not PowerManagerService's explicitly-created manager.
    pub fn sensor_manager(&self) -> Result<ContextSensorManager, CallbackFailure> {
        ContextSensorManager::get(&self.context).map_err(status_failure)
    }

    /// Original Injector.getMotionSensor query order and null fallback. Only existing shared
    /// default-wakeup queries for WRIST_TILT/SIGNIFICANT_MOTION are used. A configured positive
    /// type is not silently treated as the same query: its explicit wake-up bridge is a P1 gate
    /// until a real product input admits that branch.
    pub fn motion_sensor(&self, ids: DeviceIdleResourceIds)
        -> Result<Option<SensorReference>, CallbackFailure> {
        let manager = self.sensor_manager()?;
        let kind = self.context.context_integer_classified(ids.motion_sensor)
            .map_err(resource_failure)?;
        if kind > 0 {
            return Err(CallbackFailure::new(UnimplementedConfiguredWakeUpSensor(kind)));
        }
        if self.context.context_boolean_classified(ids.prefer_wrist_tilt)
            .map_err(resource_failure)? {
            if let Some(sensor) = manager.default_sensor(26) { return Ok(Some(sensor)); }
        }
        Ok(manager.default_sensor(17))
    }

    /// Registry registration later uses this exact Context's merged attribution tag.
    pub fn telephony_manager(&self) -> Result<Option<NativeContextTelephonyManager>, CallbackFailure> {
        self.context.telephony_manager().map_err(status_failure)
    }
}

#[cfg(native_services_image)]
use native_framework::{native_binder_death, native_sensor_manager_reference, native_system_resources_client};
