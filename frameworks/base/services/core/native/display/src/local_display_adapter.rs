// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! LocalDisplayDevice mode state, guarded by its caller's original DMS SyncRoot.
//! Construction/publication and device-info updates remain with LocalDisplayAdapter/DMS.
#![allow(missing_docs)]
#[cfg(native_services_image)]
use native_framework::native_floating_decimal as native_float_client;

use native_framework::native_display_mode::{compare_float, equal_rates, Mode};
use native_framework::native_surface_control_client::{DisplayMode, DynamicFields, ModeSpecs};
use std::collections::BTreeMap;
use std::sync::Arc;
const INVALID: i32 = -1;
const TAG: &str = "LocalDisplayAdapter";
mod properties;
pub use properties::DeviceProperties;
mod backlight;
pub use backlight::BacklightAdapter;
mod device;
mod device_info;
mod power_state;
pub use device::LocalDisplayDevice;
mod adapter;
pub use adapter::LocalDisplayAdapter;
fn warn(message: &str) { native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG, message); }
fn error(message: &str) { native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG, message); }

#[derive(Debug)]
pub struct NullMode(pub &'static str);
impl std::fmt::Display for NullMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "null {}", self.0) }
}
impl std::error::Error for NullMode {}

pub struct DeviceModes {
    pub supported: BTreeMap<i32, Arc<Mode>>,
    pub sf_modes: Vec<Arc<DisplayMode>>,
    pub active_sf_mode: Option<Arc<DisplayMode>>,
    pub active_id: i32,
    pub active_render_rate: f32,
    pub default_id: i32,
    pub default_group: i32,
    pub system_preferred_id: i32,
    pub user_preferred: Option<Arc<Mode>>,
    pub user_preferred_id: i32,
    // Original DisplayModeDirector.DesiredDisplayModeSpecs fields (not SF defaultMode ID).
    pub base_id: i32,
    pub allow_group_switching: bool,
    pub primary: [f32; 4],
    pub app_request: [f32; 4],
    pub specs_invalid: bool,
}
impl Default for DeviceModes {
    fn default() -> Self {
        Self { supported: BTreeMap::new(), sf_modes: Vec::new(), active_sf_mode: None,
            active_id: INVALID, active_render_rate: 0.0, default_id: INVALID, default_group: 0,
            system_preferred_id: INVALID, user_preferred: None, user_preferred_id: INVALID,
            // AOSP default DesiredDisplayModeSpecs.baseModeId is zero, NOT INVALID_MODE_ID.
            base_id: 0, allow_group_switching: false, primary: [0.0; 4], app_request: [0.0; 4], specs_invalid: false }
    }
}
fn matching(record: &Mode, mode: &DisplayMode) -> bool {
    record.matches(mode.fields.width, mode.fields.height, mode.fields.refresh_rate)
}
fn mode_by_id(modes: &[Arc<DisplayMode>], id: i32) -> Option<Arc<DisplayMode>> {
    let result = modes.iter().find(|m| m.fields.id == id).cloned();
    if result.is_none() { error(&format!("Can't find display mode with id {id}")); }
    result
}
impl DeviceModes {
    pub fn preferred_id(&self) -> i32 {
        if self.user_preferred_id != INVALID { self.user_preferred_id } else { self.default_id }
    }
    pub fn matching_id(&self, sf_id: i32) -> i32 {
        let Some(mode) = mode_by_id(&self.sf_modes, sf_id) else {
            error(&format!("Invalid display mode ID {sf_id}")); return INVALID;
        };
        self.supported.values().find(|record| matching(record, &mode)).map_or(INVALID, |m| m.id())
    }
    pub fn sf_id(&self, id: i32, group: i32) -> i32 {
        let mut first = INVALID;
        if let Some(record) = self.supported.get(&id) {
            for mode in &self.sf_modes {
                if matching(record, mode) {
                    if first == INVALID { first = mode.fields.id; }
                    if mode.fields.group == group { return mode.fields.id; }
                }
            }
        }
        first
    }
    /// The callback is original sendTraversalRequestLocked: post each request, without merging
    /// requests or synchronously invoking DMS. The containing adapter supplies that Handler edge.
    pub fn update(&mut self, modes: &[Arc<DisplayMode>], info: DynamicFields,
        specs: Option<&ModeSpecs>, boot_mode_supported: bool,
        mut traversal: impl FnMut()) -> Result<bool, NullMode> {
        let preferred_sf_id = info.preferred_boot_display_mode;
        let active_sf_id = info.active_mode;
        let render_rate = info.render_frame_rate;
        self.sf_modes = modes.to_vec();
        self.active_sf_mode = mode_by_id(modes, active_sf_id);
        let preferred_sf = mode_by_id(modes, preferred_sf_id);
        let mut records: Vec<Arc<Mode>> = Vec::new();
        let mut added = false;
        for (index, mode) in modes.iter().enumerate() {
            let field = mode.fields;
            let mut alternatives = Vec::new();
            for (other_index, other) in modes.iter().enumerate() {
                let other = other.fields;
                if other_index != index && other.width == field.width && other.height == field.height
                    && other.refresh_rate != field.refresh_rate && other.group == field.group {
                    alternatives.push(other.refresh_rate);
                }
            }
            alternatives.sort_by(compare_float);
            // New-list dedup deliberately does NOT compare HDR types; old-list reuse does.
            if records.iter().any(|r| matching(r, mode) && equal_rates(&alternatives, r.alternatives())) { continue; }
            let mut hdr = mode.supported_hdr_types.clone(); hdr.sort_unstable();
            let existing = self.supported.values().find(|r| matching(r, mode)
                && equal_rates(&alternatives, r.alternatives()) && hdr.as_slice() == r.hdr_types());
            let record = match existing {
                Some(record) => record.clone(),
                None => { added = true; Arc::new(crate::display_service::display_adapter::create_mode(field.width,
                    field.height, field.refresh_rate, &alternatives, &mode.supported_hdr_types)) },
            };
            records.push(record);
        }
        let mut active = None;
        for record in &records {
            if matching(record, self.active_sf_mode.as_deref().ok_or(NullMode("active SF mode"))?) {
                active = Some(record.clone()); break;
            }
        }
        let mut preferred_changed = false;
        if preferred_sf_id != INVALID {
            if let Some(preferred) = preferred_sf {
                if let Some(record) = records.iter().find(|r| matching(r, &preferred)) {
                    if boot_mode_supported && self.system_preferred_id != record.id() {
                        self.system_preferred_id = record.id(); preferred_changed = true;
                    }
                }
            }
        }
        let mut active_changed = false;
        if self.active_id != INVALID {
            let record = active.as_ref().ok_or(NullMode("active display mode record"))?;
            if self.active_id != record.id() {
                native_framework::native_log_output::debug(native_framework::native_log_output::SYSTEM, TAG,
                    &format!("The active mode was changed from SurfaceFlinger or the display device to {record}"));
                self.active_id = record.id(); active_changed = true; traversal();
            }
        }
        let mut render_changed = false;
        if self.active_render_rate > 0.0 && self.active_render_rate != render_rate {
            native_framework::native_log_output::debug(native_framework::native_log_output::SYSTEM, TAG,
                &format!("The render frame rate was changed from SurfaceFlinger or the display device to {}",
                    native_float_client::to_string(render_rate)));
            self.active_render_rate = render_rate; render_changed = true; traversal();
        }
        if self.base_id != INVALID {
            let specs = specs.ok_or(NullMode("SurfaceControl.DesiredDisplayModeSpecs"))?;
            let active_base = self.matching_id(specs.default_mode);
            if active_base == INVALID || self.base_id != active_base
                || self.primary != [specs.primary_physical_min, specs.primary_physical_max,
                    specs.primary_render_min, specs.primary_render_max]
                || self.app_request != [specs.app_physical_min, specs.app_physical_max,
                    specs.app_render_min, specs.app_render_max] {
                self.specs_invalid = true; traversal();
            }
        }
        if records.len() == self.supported.len() && !added {
            return Ok(active_changed || preferred_changed || render_changed);
        }
        self.supported.clear();
        for record in records { self.supported.insert(record.id(), record); }
        let reset_default = if self.default_id == INVALID { true }
            else if added && active_changed {
                native_framework::native_log_output::debug(native_framework::native_log_output::SYSTEM, TAG,
                    "New display modes are added and the active mode has changed, use active mode as default mode."); true
            }
            else if self.sf_id(self.default_id, self.default_group) < 0 {
                warn("Default display mode no longer available, using currently active mode as default."); true
            } else { false };
        if reset_default {
            self.default_id = active.as_ref().ok_or(NullMode("active display mode record"))?.id();
            self.default_group = self.active_sf_mode.as_ref().ok_or(NullMode("active SF mode"))?.fields.group;
            self.active_render_rate = render_rate;
        }
        if !self.supported.contains_key(&self.base_id) {
            if self.base_id != INVALID { warn("DisplayModeSpecs base mode no longer available, using currently active mode."); }
            self.base_id = active.as_ref().ok_or(NullMode("active display mode record"))?.id();
            self.specs_invalid = true;
        }
        if let Some(preferred) = &self.user_preferred {
            self.user_preferred_id = self.supported.values().find(|m|
                preferred.matches(m.width(), m.height(), m.refresh_rate())).map_or(INVALID, |m| m.id());
        }
        if !self.supported.contains_key(&self.active_id) {
            if self.active_id != INVALID { warn("Active display mode no longer available, reverting to default mode."); }
            self.active_id = self.preferred_id();
        }
        traversal();
        Ok(true)
    }
    /// Caller performs updateDeviceInfoLocked only when this returns true.
    pub fn update_active(&mut self, sf_id: i32, render_rate: f32) -> Result<bool, NullMode> {
        if self.active_sf_mode.as_ref().ok_or(NullMode("active SF mode"))?.fields.id == sf_id
            && self.active_render_rate == render_rate { return Ok(false); }
        self.active_sf_mode = mode_by_id(&self.sf_modes, sf_id);
        self.active_id = self.matching_id(sf_id);
        if self.active_id == INVALID { warn(&format!("In unknown mode after setting allowed modes, activeModeId={sf_id}")); }
        self.active_render_rate = render_rate;
        Ok(true)
    }
}
