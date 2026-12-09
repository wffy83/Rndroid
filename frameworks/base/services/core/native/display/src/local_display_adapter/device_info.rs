// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LocalDisplayDevice.getDisplayDeviceInfoLocked, preserving partial construction on failure.
use super::{device::lock, LocalDisplayDevice, NullMode};
use crate::display_service::{display_device_config::Result, display_device_info::{DisplayDeviceInfo, InfoReference}};
use native_framework::display_geometry::{self as geometry, resource};
use std::sync::{Arc, Mutex};
mod r { include!(concat!(env!("OUT_DIR"), "/display_device_resource_ids.rs")); }
use r::*;
impl LocalDisplayDevice {
    pub(super) fn invalidate_info(&self) { *lock(&self.info) = None; }
    fn current_info(&self) -> Result<InfoReference> {
        lock(&self.info).clone().ok_or_else(|| NullMode("LocalDisplayDevice.mInfo").into())
    }
    pub(super) fn info(&self) -> Result<InfoReference> {
        let _guard = self.adapter.sync_root.enter();
        if let Some(info) = lock(&self.info).clone() { return Ok(info); }
        // AOSP assigns mInfo BEFORE any mode/config/resource reads. If one throws, a later
        // call sees that same partially initialized object; do not roll back or rebuild it.
        *lock(&self.info) = Some(Arc::new(Mutex::new(DisplayDeviceInfo::default())));
        {
            let info = self.current_info()?; let mut info = lock(&info);
            let properties = lock(&self.properties); let modes = &properties.modes;
            let active = modes.active_sf_mode.as_ref().ok_or(NullMode("active SF mode"))?;
            info.width = active.fields.width; info.height = active.fields.height;
            info.mode_id = modes.active_id; info.render_frame_rate = modes.active_render_rate;
            info.default_mode_id = modes.preferred_id();
            info.supported_modes = Arc::new(modes.supported.values().cloned().collect());
            info.color_mode = properties.active_color_mode; info.allm_supported = properties.allm_supported;
            info.game_content_supported = properties.game_content_supported;
            info.supported_color_modes = properties.color_modes.clone(); info.hdr = properties.hdr.clone();
            info.app_vsync_offset = active.fields.app_vsync_offset; info.presentation_deadline = active.fields.presentation_deadline;
            let state = lock(&self.state); info.state = state.state; info.committed_state = state.committed;
            info.unique_id = Some(self.unique_id.clone()); info.physical_address = Some(self.physical_id);
        }
        // Evaluate the original left-hand mInfo reference before each resource RHS. No Rust
        // data lock spans calls into another owner; subsequent statements reread mInfo.
        macro_rules! put { ($field:ident, $value:expr) => {{
            let target = lock(&self.info).clone(); let value = $value;
            let target = target.ok_or(NullMode("LocalDisplayDevice.mInfo"))?;
            lock(&target).$field = value;
        }}; }
        put!(density_dpi, self.logical_density()?);
        {
            let info = self.current_info()?; let mut info = lock(&info); let properties = lock(&self.properties);
            let active = properties.modes.active_sf_mode.as_ref().ok_or(NullMode("active SF mode"))?;
            info.x_dpi = active.fields.x_dpi; info.y_dpi = active.fields.y_dpi;
            let static_info = properties.static_info.as_ref().ok_or(NullMode("static display info"))?;
            info.product_info = static_info.device_product_info.clone();
            if static_info.fields.secure { info.flags = (1 << 2) | (1 << 3); }
        }
        let context = self.overlay.get()?;
        let resources = resource(context.context_resources())?;
        lock(&*self.current_info()?).flags |= 1;
        // The flag write precedes the first Resources dereference, as in the original.
        let resources = resources.ok_or_else(
            native_framework::native_context_sdk::null_pointer_failure)?;
        if self.first {
            if resource(resources.boolean(CONFIG_MAINBUILTINDISPLAYISROUND))?
                || (native_framework::native_build_time::is_emulator()? && native_framework::native_system_properties::get_boolean("ro.emulator.circular", false)?) {
                lock(&*self.current_info()?).flags |= 1 << 8;
            }
        } else {
            if !resource(resources.boolean(CONFIG_LOCALDISPLAYSMIRRORCONTENT))? {
                lock(&*self.current_info()?).flags |= 1 << 7;
            }
            let ports = resource(context.context_int_array(CONFIG_LOCALPRIVATEDISPLAYPORTS))?;
            if ports.contains(&((self.physical_id & 0xff) as i32)) { lock(&*self.current_info()?).flags |= 1 << 4; }
        }
        if geometry::mask_cutout(&resources, &self.unique_id)? { lock(&*self.current_info()?).flags |= 1 << 11; }
        let (max_width, max_height, width, height) = {
            let info = self.current_info()?; let info = lock(&info);
            // DisplayUtils uses strictly greater WIDTH, not pixel area or height as tie-break.
            let mut max = None; let mut max_width = 0;
            for mode in info.supported_modes.iter() { if mode.width() > max_width { max_width = mode.width(); max = Some(mode); } }
            let (w, h) = max.map_or((info.width, info.height), |mode| (mode.width(), mode.height()));
            (w, h, info.width, info.height)
        };
        put!(cutout, geometry::cutout(&resources, &self.unique_id, max_width, max_height, width, height)?);
        put!(rounded_corners, geometry::rounded_corners(&resources, &self.unique_id, max_width, max_height, width, height)?);
        put!(install_orientation, lock(&self.properties).static_info.as_ref().ok_or(NullMode("static display info"))?.fields.install_orientation);
        put!(shape, Some(geometry::shape(&resources, &self.unique_id, max_width, max_height, width, height)?));
        put!(name, self.display_device_config()?.name().map(str::to_owned));
        let internal = lock(&self.properties).static_info.as_ref().ok_or(NullMode("static display info"))?.fields.is_internal;
        {
            let info = self.current_info()?; let mut info = lock(&info);
            info.kind = if internal { 1 } else { 2 }; info.touch = if internal { 1 } else { 2 };
            info.flags |= if internal { 1 << 1 } else { 1 << 6 };
        }
        let unnamed = lock(&*self.current_info()?).name.is_none();
        if unnamed {
            put!(name, Some(if internal { resource(resources.string(DISPLAY_MANAGER_BUILT_IN_DISPLAY_NAME))? }
                else { resource(self.adapter.context.context_string_classified(DISPLAY_MANAGER_HDMI_DISPLAY_NAME))? }));
        }
        put!(frame_rate_overrides, lock(&self.properties).frame_rate_overrides.clone());
        {
            let info = self.current_info()?; let mut info = lock(&info);
            info.flags |= 1 << 13; info.brightness_min = 0.0; info.brightness_max = 1.0;
        }
        put!(brightness_default, self.display_device_config()?.global.brightness_default);
        put!(hdr_sdr_ratio, lock(&self.state).hdr_sdr_ratio);
        self.current_info()
    }
}
