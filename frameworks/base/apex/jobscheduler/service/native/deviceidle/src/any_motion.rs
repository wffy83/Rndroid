// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Reached AnyMotionDetector constructor, originally in service-jobscheduler's java/**/*.java.
//! No measurement is started by construction; the same Context PowerManager, SensorManager
//! and AppSchedulingModuleThread Handler references are retained in this original owner.
#![allow(dead_code)]

use native_framework::native_context_impl::NativeContextPowerManager;
use native_handler_runtime::{CallbackFailure, Handler};
use native_monitor_client::Monitor;
use native_power_manager_client::PowerWakeLock;
use native_sensor_manager_reference::{SensorManagerReference, SensorReference};
use std::sync::{Arc, Mutex};

/// Original DeviceIdleCallback, retained by the detector without scheduling a callback here.
pub trait AnyMotionDeviceIdleCallback: Send + Sync {
    /// Original result codes: UNKNOWN=-1, STATIONARY=0, MOVED=1.
    fn on_any_motion_result(&self, result: i32) -> Result<(), CallbackFailure>;
}

struct Vector3 { uptime_millis: i64, x: f32, y: f32, z: f32 }
struct RunningSignalStats {
    previous_vector: Option<Vector3>, current_vector: Option<Vector3>,
    running_sum: Vector3, energy: f32, sample_count: i32,
}
impl RunningSignalStats {
    fn new() -> Self {
        Self { previous_vector: None, current_vector: None,
            running_sum: Vector3 { uptime_millis: 0, x: 0.0, y: 0.0, z: 0.0 },
            energy: 0.0, sample_count: 0 }
    }
}
struct State {
    measurement_in_progress: bool, measurement_timeout_active: bool,
    wake_lock_timeout_active: bool, sensor_restart_active: bool,
    state: i32, current_gravity_vector: Option<Vector3>, previous_gravity_vector: Option<Vector3>,
    running_stats: RunningSignalStats,
}

/// One original constructor object. Measurement/check/stop paths are not yet exposed by this
/// reached slice and must not be inferred from the presence of these original initial fields.
pub struct NativeAnyMotionDetector {
    monitor: Monitor,
    wake_lock: PowerWakeLock,
    handler: Handler,
    sensor_manager: SensorManagerReference,
    accel_sensor: Option<SensorReference>,
    callback: Arc<dyn AnyMotionDeviceIdleCallback>,
    threshold_angle: f32,
    num_sufficient_samples: i32,
    state: Mutex<State>,
}
impl NativeAnyMotionDetector {
    /// Preserves newWakeLock→setReferenceCounted(false)→getDefaultSensor(ACCELEROMETER).
    pub fn new(power: &NativeContextPowerManager, handler: Handler,
        sensor_manager: SensorManagerReference, callback: Arc<dyn AnyMotionDeviceIdleCallback>,
        threshold_angle: f32) -> binder::Result<Self> {
        let monitor = Monitor::new();
        let wake_lock;
        let accel_sensor;
        {
            let _monitor = monitor.enter();
            wake_lock = power.new_wake_lock(1, "AnyMotionDetector")?;
            wake_lock.set_reference_counted(false);
            accel_sensor = sensor_manager.default_sensor(1);
        }
        Ok(Self { monitor, wake_lock, handler, sensor_manager, accel_sensor, callback,
            threshold_angle, num_sufficient_samples: (2500.0_f64 / 40.0).ceil() as i32,
            state: Mutex::new(State { measurement_in_progress: false,
                measurement_timeout_active: false, wake_lock_timeout_active: false,
                sensor_restart_active: false, state: 0, current_gravity_vector: None,
                previous_gravity_vector: None, running_stats: RunningSignalStats::new() }) })
    }
    /// Original hasSensor performs no registration or measurement.
    pub fn has_sensor(&self) -> bool { self.accel_sensor.is_some() }
}

#[cfg(native_services_image)]
use native_framework::{native_power_manager_client, native_sensor_manager_reference};
