// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LocalDisplayDevice.requestDisplayStateLocked and its deferred hardware work.
#[cfg(native_services_image)]
use native_framework::native_floating_decimal as native_float_client;

use super::device::{lock, LocalDisplayDevice};
use crate::display_service::{display_device::DisplayStateWork, display_device_config::{failure, Result}, power_trace as trace};
use native_framework::native_display_client::{is_suspended_state, state_to_string};
use native_float_client::to_string as number;
use std::sync::Arc;

impl LocalDisplayDevice {
    pub(super) fn request_power_state(self: Arc<Self>, state: i32, brightness: f32, sdr: f32)
        -> Result<Option<DisplayStateWork>> {
        let (old, state_changed, brightness_changed) = {
            let fields = lock(&self.state);
            (fields.state, fields.state != state, fields.brightness != brightness || fields.sdr_brightness != sdr)
        };
        if !state_changed && !brightness_changed { return Ok(None); }
        if state_changed {
            lock(&self.state).state = state;
            self.power_info_changed();
        }
        Ok(Some(Box::new(move || {
            let mut current = old;
            if is_suspended_state(old) || old == 0 {
                if !is_suspended_state(state) {
                    self.set_power_state(state)?; current = state;
                } else if state == 4 || old == 4 {
                    self.set_power_state(3)?; current = 3;
                } else if state == 6 || old == 6 {
                    self.set_power_state(2)?; current = 2;
                } else if old != 0 { return Ok(()); }
            }
            if brightness_changed {
                self.set_power_brightness(brightness, sdr)?;
                let mut fields = lock(&self.state);
                fields.brightness = brightness; fields.sdr_brightness = sdr;
            }
            if state != current { self.set_power_state(state)?; }
            Ok(())
        })))
    }
    fn power_info_changed(self: &Arc<Self>) {
        self.invalidate_info();
        self.adapter.send_device_event(self.clone(), crate::display_service::display_adapter::CHANGED);
    }
    fn set_power_state(self: &Arc<Self>, state: i32) -> Result<()> {
        if lock(&self.state).sidekick_active {
            let _trace = trace::Scope::begin("SidekickInternal#endDisplayControl");
            return Err(failure("Unfinished Android path", "SidekickInternal.endDisplayControl owner protocol"));
        }
        let mode = match state { 1 => 0, 3 => 1, 4 => 3, 6 => 4, _ => 2 };
        {
            let _trace = trace::Scope::begin(&format!("setDisplayState(id={}, state={})", self.physical_id, state_to_string(state)));
            native_framework::native_surface_control_client::set_display_power_mode(&self.token, mode);
            trace::counter("DisplayPowerMode", mode);
        }
        {
            let _root = self.adapter.sync_root.enter();
            lock(&self.state).committed = state;
            self.power_info_changed();
        }
        if is_suspended_state(state) && state != 1 && self.sidekick.is_some() && !lock(&self.state).sidekick_active {
            let _trace = trace::Scope::begin("SidekickInternal#startDisplayControl");
            return Err(failure("Unfinished Android path", "SidekickInternal.startDisplayControl owner protocol"));
        }
        Ok(())
    }
    fn set_power_brightness(self: &Arc<Self>, brightness: f32, sdr: f32) -> Result<()> {
        if brightness.is_nan() || sdr.is_nan() { return Ok(()); }
        let _trace = trace::Scope::begin(&format!("setDisplayBrightness(id={}, brightnessState={}, sdrBrightnessState={})",
            self.physical_id, number(brightness), number(sdr)));
        let backlight = if brightness == -1.0 { -1.0 } else {
            self.display_device_config()?.global.backlight_from_brightness(brightness)
        };
        let sdr_backlight = if sdr == -1.0 { -1.0 } else {
            self.display_device_config()?.global.backlight_from_brightness(sdr)
        };
        let nits = self.display_device_config()?.global.nits_from_backlight(backlight);
        let sdr_nits = self.display_device_config()?.global.nits_from_backlight(sdr_backlight);
        self.backlight.set_backlight(sdr_backlight, sdr_nits, backlight, nits)?;
        trace::counter("ScreenBrightness", native_framework::native_brightness_conversion_client::float_to_int(brightness));
        trace::counter("SdrScreenBrightness", native_framework::native_brightness_conversion_client::float_to_int(sdr));
        if self.display_device_config()?.has_sdr_to_hdr_ratio_spline() {
            let ratio = if nits != -1.0 && sdr_nits != -1.0 {
                let value = nits / sdr_nits;
                if value.is_nan() || value > 1.0 { value } else { 1.0 }
            } else { f32::NAN };
            if !native_framework::native_brightness_conversion_client::float_equals(lock(&self.state).hdr_sdr_ratio, ratio) {
                let _root = self.adapter.sync_root.enter();
                lock(&self.state).hdr_sdr_ratio = ratio;
                self.power_info_changed();
            }
        }
        Ok(())
    }
}
