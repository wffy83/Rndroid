// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! LightsService construction, original LocalService/backlight and early Binder query path.
//! Application light sessions and the remaining LogicalLight operations are not yet complete.
#![allow(missing_docs)]
#[cfg(native_services_image)]
use native_framework::native_floating_decimal as native_float_client;

use android_hardware_light::aidl::android::hardware::light::{ILights::ILights,
    HwLight::HwLight, HwLightState::HwLightState, LightType::LightType,
    BrightnessMode::BrightnessMode, FlashMode::FlashMode};
use binder::{Strong, ExceptionCode};
use native_framework::native_binder_death::{BinderDeathRecipient, is_remote_aidl_exception_status};
use native_framework::native_handler_runtime::{Handler, MessageQueue};
use native_framework::native_local_services::{self, DuplicateService};
use native_monitor_client::Monitor;
use std::{collections::BTreeMap, sync::{Arc, Mutex, MutexGuard}};
type Error = Box<dyn std::error::Error + Send + Sync>;
mod binder_service;
pub use binder_service::LightsLifecycle;
pub type Result<T> = std::result::Result<T, Error>;
const TAG: &str = "LightsService";
const LOCAL_SERVICE: &str = "com.android.server.lights.LightsManager";
const HAL: &str = "android.hardware.light.ILights/default";
fn lock<T>(v: &Mutex<T>) -> MutexGuard<'_, T> { v.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }
fn log_error(message: &str) { native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG, message); }
extern "C" {
    fn native_lights_set_hidl(id: i32, color: i32, mode: i32, on: i32, off: i32, brightness: i32);
    fn native_lights_trace_begin(name: *const std::ffi::c_char);
    fn native_lights_trace_end();
}
struct Trace;
impl Trace {
    fn new(id: i32, color: i32) -> Self {
        let name = std::ffi::CString::new(format!("setLightState({id}, 0x{:x})", color as u32)).unwrap();
        unsafe { native_lights_trace_begin(name.as_ptr()); } Self
    }
}
impl Drop for Trace { fn drop(&mut self) { unsafe { native_lights_trace_end(); } } }

// Unlike PowerStats' class-static cache, this is one supplier per original LightsService.
struct VintfHalCache {
    monitor: Monitor,
    instance: Mutex<Option<Strong<dyn ILights>>>,
    recipient: BinderDeathRecipient,
}
impl VintfHalCache {
    fn new() -> Arc<Self> {
        Arc::new_cyclic(|weak: &std::sync::Weak<Self>| {
            let weak = weak.clone();
            Self { monitor: Monitor::new(), instance: Mutex::new(None),
                recipient: BinderDeathRecipient::new(move |_| {
                    if let Some(cache) = weak.upgrade() {
                        let _guard = cache.monitor.enter();
                        *lock(&cache.instance) = None;
                    }
                    Ok(())
                }) }
        })
    }
    fn get(&self) -> Result<Option<Strong<dyn ILights>>> {
        let _guard = self.monitor.enter();
        let cached = lock(&self.instance).clone();
        if cached.is_some() { return Ok(cached); }
        if let Some(binder) = native_framework::native_framework_service_manager::wait_for_declared_service(HAL)? {
            native_framework::native_framework_binder_client::allow_blocking(&binder);
            let service = binder.clone().into_interface::<dyn ILights>()?;
            *lock(&self.instance) = Some(service);
            if let Err(error) = self.recipient.link(&binder) {
                if !error.is_remote_failure() { return Err(error.into()); }
                // Original catch retains mInstance; no retry or empty-HAL substitution.
                log_error(&format!("Unable to register DeathRecipient for Lights HAL: {error}"));
            }
        }
        Ok(lock(&self.instance).clone())
    }
    fn required(&self) -> Result<Strong<dyn ILights>> {
        self.get()?.ok_or_else(|| binder::Status::new_exception_str(ExceptionCode::NULL_POINTER,
            Some("Lights HAL supplier returned null")).into())
    }
}
#[derive(Default)]
struct LightState {
    color: i32, mode: i32, on_ms: i32, off_ms: i32, brightness_mode: i32,
    last_brightness_mode: i32, last_color: i32,
    vr_mode: bool, low_persistence_for_vr: bool, initialized: bool,
}
pub(crate) struct LightImpl {
    hw: HwLight,
    hal: Option<Arc<VintfHalCache>>,
    monitor: Monitor,
    state: Mutex<LightState>,
}
impl LightImpl {
    fn new(hw: HwLight, hal: Option<Arc<VintfHalCache>>) -> Self {
        Self { hw, hal, monitor: Monitor::new(), state: Mutex::new(LightState::default()) }
    }
    pub(crate) fn set_brightness(&self, brightness: f32) -> std::result::Result<(), LightFailure> {
        if brightness.is_nan() {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
                &format!("Brightness is not valid: {}", native_float_client::to_string(brightness)));
            return Ok(());
        }
        let _guard = self.monitor.enter();
        let value = native_framework::native_brightness_conversion_client::float_to_int(brightness) & 0xff;
        self.set_light_locked((0xff000000u32 as i32) | value << 16 | value << 8 | value, 0, 0, 0, 0)
            .map_err(LightFailure)
    }
    fn set_light_locked(&self, color: i32, flash: i32, on: i32, off: i32, brightness_mode: i32) -> Result<()> {
        let brightness_mode = {
            let mut state = lock(&self.state);
            let mode = if state.vr_mode && state.low_persistence_for_vr { 2 }
                else if brightness_mode == 2 { state.last_brightness_mode } else { brightness_mode };
            if state.initialized && state.color == color && state.mode == flash
                && state.on_ms == on && state.off_ms == off && state.brightness_mode == mode { return Ok(()); }
            // State is committed BEFORE the HAL call, and is not rolled back on any failure.
            state.initialized = true; state.last_color = state.color; state.color = color;
            state.mode = flash; state.on_ms = on; state.off_ms = off; state.brightness_mode = mode;
            mode
        }; // No Rust mutable borrow crosses a potentially reentrant Binder call; monitor stays held.
        let _trace = Trace::new(self.hw.id, color);
        if let Some(hal) = &self.hal {
            let state = HwLightState { color, flashMode: FlashMode((flash as i8) as _), flashOnMs: on,
                flashOffMs: off, brightnessMode: BrightnessMode((brightness_mode as i8) as _) };
            if let Err(error) = hal.required().and_then(|hal| hal.setLightState(self.hw.id, &state).map_err(Into::into)) {
                if caught_remote(&*error) || is_unsupported(&*error) {
                    log_error(&format!("Failed issuing setLightState: {error}"));
                } else { return Err(error); }
            }
        } else { unsafe { native_lights_set_hidl(self.hw.id, color, flash, on, off, brightness_mode); } }
        Ok(())
    }
    pub(crate) fn turn_off(&self) -> std::result::Result<(), LightFailure> {
        self.set_flashing(0, 0, 0, 0)
    }

    pub(crate) fn set_flashing(&self, color: i32, mode: i32, on: i32, off: i32)
        -> std::result::Result<(), LightFailure> {
        let _guard = self.monitor.enter();
        self.set_light_locked(color, mode, on, off, 0) // BRIGHTNESS_MODE_USER
            .map_err(LightFailure)
    }
}
pub struct LightsService {
    monitor: Monitor,
    _handler: Handler,
    // Full original map remains owned here, including entries not indexed by system type.
    by_id: BTreeMap<i32, Arc<LightImpl>>,
    by_type: [Option<Arc<LightImpl>>; 8],
}
impl LightsService {
    /// Caller supplies the original constructor thread's Looper queue, not DisplayThread.
    pub fn new(queue: &MessageQueue) -> Result<Arc<Self>> {
        let monitor = Monitor::new();
        let handler = queue.create_handler(false, false);
        let supplier = VintfHalCache::new();
        let hal = if supplier.get()?.is_some() { Some(supplier) } else { None };
        let mut by_id = BTreeMap::new();
        if let Some(hal) = &hal {
            match hal.required().and_then(|hal| hal.getLights().map_err(Into::into)) {
                Ok(lights) => for hw in lights {
                    by_id.insert(hw.id, Arc::new(LightImpl::new(hw, Some(hal.clone()))));
                },
                Err(error) if caught_remote(&*error) => {
                    log_error(&format!("Unable to get lights from HAL: {error}"));
                },
                Err(error) => return Err(error),
            }
        } else {
            for id in 0..8 {
                by_id.insert(id, Arc::new(LightImpl::new(HwLight { id, ordinal: 1,
                    r#type: LightType(id as _) }, None)));
            }
        }
        let mut by_type: [Option<Arc<LightImpl>>; 8] = Default::default();
        // Deliberately original keyAt(i), not HwLight.type. Do not silently correct AOSP here.
        for (&id, light) in by_id.iter().rev() {
            if (0..8).contains(&id) { by_type[id as usize] = Some(light.clone()); }
        }
        Ok(Arc::new(Self { monitor, _handler: handler, by_id, by_type }))
    }
    /// Local half of original onStart, before Binder publication.
    pub(crate) fn publish_local(self: &Arc<Self>) -> std::result::Result<(), DuplicateService> {
        if native_local_services::add_typed_service(LOCAL_SERVICE, self.clone()) != 0 {
            return Err(DuplicateService);
        }
        Ok(())
    }

    pub(crate) fn get_local_service() -> Option<Arc<Self>> {
        native_local_services::get_typed_service(LOCAL_SERVICE)
            .map(|owner| owner.downcast::<Self>().expect("LightsManager provider type"))
    }

    pub(crate) fn get_light(&self, id: i32) -> Option<Arc<LightImpl>> {
        self.by_type.get(id as usize)?.clone()
    }
}

/// Retains the owner failure and its diagnostic at the LocalService boundary.
pub(crate) struct LightFailure(Error);

impl std::fmt::Display for LightFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.0, formatter)
    }
}

impl std::fmt::Debug for LightFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, formatter)
    }
}

impl std::error::Error for LightFailure {}

fn caught_remote(error: &(dyn std::error::Error + 'static)) -> bool {
    error.downcast_ref::<binder::Status>().map_or(false, is_remote_aidl_exception_status)
        || error.downcast_ref::<native_framework::native_binder_death::BinderFailure>().map_or(false, |e| e.is_remote_aidl_exception())
}
fn is_unsupported(error: &(dyn std::error::Error + 'static)) -> bool {
    error.downcast_ref::<binder::Status>().map_or(false, |e| e.exception_code() == ExceptionCode::UNSUPPORTED_OPERATION)
        || error.downcast_ref::<native_framework::native_binder_death::BinderFailure>().map_or(false,
            |e| e.exception_code == ExceptionCode::UNSUPPORTED_OPERATION as i32)
}
