// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! CameraPrivacyLightController's original construction and hardware-list decision.
//! The active camera-light branch remains explicit until its AppOps/session/ALS path closes.
use super::{Failure, Result};
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextAppOpsManager, NativeAppOpsConstructionError};
use native_framework::native_handler_runtime::{Handler, HandlerExecutor};
use native_framework::native_lights_manager_client::SystemLightsManager;
use native_framework::native_system_sensor_manager::ContextSensorManager;

pub(super) struct CameraPrivacyLightController {
    _context: NativeApplicationContext,
    _handler: Handler,
    _executor: HandlerExecutor,
    _app_ops: Option<NativeContextAppOpsManager>,
    _lights: SystemLightsManager,
    _sensors: ContextSensorManager,
    _day_color: u32,
    _night_color: u32,
    _moving_average_interval: i64,
    _night_threshold: i64,
}
impl CameraPrivacyLightController {
    pub(super) fn new(context: &NativeApplicationContext) -> Result<Self> {
        // Android Math.log's existing native implementation is libm log (Math.c:65).
        // Keep its calculation/narrowing rather than introducing a Rust ICU/math engine.
        extern "C" { #[link_name = "log"] fn platform_math_log(value: f64) -> f64; }
        let multiplier = 1.0 / unsafe { platform_math_log(1.1) };
        let handler = crate::native_fg_thread::FgThread::process_shared()?.handler().create_handler(false, false);
        let executor = HandlerExecutor::new(&handler);
        let app_ops = context.appops_manager().map_err(|error| -> Failure { match error {
            NativeAppOpsConstructionError::Framework(status) => status.into(),
            NativeAppOpsConstructionError::Pending(message) => message.into(),
        } })?;
        let lights = context.lights_manager()?;
        let sensors = ContextSensorManager::get(context)?;
        let day_color = context.context_color(super::r::CAMERA_PRIVACY_LIGHT_DAY)?;
        let night_color = context.context_color(super::r::CAMERA_PRIVACY_LIGHT_NIGHT)?;
        let moving_average_interval = i64::from(context.context_integer_classified(
            super::r::CONFIG_CAMERAPRIVACYLIGHTALSAVERAGINGINTERVALMILLIS)?);
        let threshold = context.context_integer_classified(super::r::CONFIG_CAMERAPRIVACYLIGHTALSNIGHTTHRESHOLD)?;
        // Rust's float-to-int saturation/NaN conversion matches Java's narrowing conversion.
        let night_threshold = (unsafe { platform_math_log(f64::from(threshold)) } * multiplier) as i64;
        // Original nullable Context result is dereferenced only here, after all Resources reads.
        let lights = lights.ok_or_else(|| super::exception(binder::ExceptionCode::NULL_POINTER,
            "java.lang.NullPointerException", "CameraPrivacyLightController.mLightsManager is null"))?;
        let available = lights.get_lights()?.ok_or_else(|| super::exception(binder::ExceptionCode::NULL_POINTER,
            "java.lang.NullPointerException", "LightsManager.getLights returned null"))?;
        let mut camera_lights = Vec::new();
        for light in available {
            let light = light.ok_or_else(|| super::exception(binder::ExceptionCode::NULL_POINTER,
                "java.lang.NullPointerException", "LightsManager.getLights contains a null Light"))?;
            if light.kind == 9 { camera_lights.push(light); }
        }
        if !camera_lights.is_empty() {
            // Not a hardware absence result and not a completed constructor: no fake active
            // watcher/session or substitute policy. This branch is still a required closure if reached.
            return Err("Native CameraPrivacyLightController active camera-light AppOps/session/ALS path is not implemented".into());
        }
        // AOSP returns here with mLightSensor=null; do not register AppOps or query TYPE_LIGHT.
        Ok(Self { _context: context.clone(), _handler: handler, _executor: executor,
            _app_ops: app_ops, _lights: lights, _sensors: sensors, _day_color: day_color,
            _night_color: night_color, _moving_average_interval: moving_average_interval,
            _night_threshold: night_threshold })
    }
}
