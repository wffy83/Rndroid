// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original LocalDisplayAdapter.BacklightAdapter; selection does not create a Lights authority.
use binder::SpIBinder;
use crate::lights_service::{LightImpl, LightsService};
use std::sync::Arc;
use native_framework::native_surface_control_client::{display_brightness_support, set_display_brightness};
use std::sync::atomic::{AtomicBool, Ordering};
pub struct BacklightAdapter {
    token: SpIBinder,
    backlight: Option<Arc<LightImpl>>,
    use_surface_control: bool,
    force_surface_control: AtomicBool,
}
impl BacklightAdapter {
    pub fn new(token: SpIBinder, first_display: bool) -> binder::Result<Self> {
        let use_surface_control = display_brightness_support(&token);
        let backlight = if !use_surface_control && first_display {
            LightsService::get_local_service().ok_or_else(|| binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER, Some("LightsManager LocalService is null")))?.get_light(0)
        } else { None };
        Ok(Self { token, backlight, use_surface_control, force_surface_control: AtomicBool::new(false) })
    }
    pub fn set_force_surface_control(&self, value: bool) { self.force_surface_control.store(value, Ordering::SeqCst); }
    pub fn set_backlight(&self, sdr: f32, sdr_nits: f32, value: f32, nits: f32)
        -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        if self.use_surface_control || self.force_surface_control.load(Ordering::SeqCst) {
            if native_framework::native_brightness_conversion_client::float_equals(sdr, f32::NAN) {
                set_display_brightness(&self.token, value, -1.0, value, -1.0)?;
            } else { set_display_brightness(&self.token, sdr, sdr_nits, value, nits)?; }
        } else if let Some(backlight) = &self.backlight { backlight.set_brightness(value)?; }
        // Original ignores SurfaceControl's boolean; it does not retry or select another HAL.
        Ok(())
    }
}
