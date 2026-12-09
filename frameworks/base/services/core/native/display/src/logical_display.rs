// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/display/LogicalDisplay.java
// Copyright (C) 2012 The Android Open Source Project

//! Original LogicalDisplay device/validity and reached query fields. This is not a substitute
//! DMS: Mapper publication, WM projection and notifications
//! are still separate unfinished consumers. All operations use the original DMS SyncRoot.
#![allow(missing_docs)]
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::display_service::{display_device::DisplayDevice, display_device_info::InfoReference,
    display_device_repository::DisplayDeviceRepository, display_device_config::{Result, failure}, SyncRoot};
use native_framework::native_system_properties::WriteError;
use native_framework::native_surface_control_client::BorrowedTransaction;
use native_framework::native_display_info::{DisplayInfo, RefreshRateRange, ThermalRefreshRates, thermal_rates_equal};
use native_framework::native_display_event_receiver::FrameRateOverride;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
struct State {
    requested_color_mode: i32,
    has_content: bool,
    requested_minimal_post_processing: bool,
    display_offset_x: i32,
    display_offset_y: i32,
    scaling_disabled: bool,
    desired_specs: crate::display_service::mode::DesiredDisplayModeSpecs,
    primary: Option<Arc<dyn DisplayDevice>>,
    primary_info: Option<InfoReference>,
    base_info: DisplayInfo,
    // Original DisplayInfoProxy: immutable references shared with its callers.
    info: Option<Arc<DisplayInfo>>,
    override_info: Option<DisplayInfo>,
    dirty: bool,
    enabled: bool,
    in_transition: bool,
    group_id: i32,
    group_name: Option<Vec<u16>>,
    position: i32,
    lead: i32,
    thermal_brightness_id: Vec<u16>,
    user_disabled_hdr_types: Arc<Vec<i32>>,
    layout_limited_refresh_rate: Option<Arc<RefreshRateRange>>,
    thermal_refresh_rates: ThermalRefreshRates,
    frame_rates: Option<Arc<Vec<Arc<FrameRateOverride>>>>,
    pending_frame_rate_uids: Arc<Mutex<BTreeSet<i32>>>,
}
pub struct LogicalDisplay {
    sync_root: Arc<SyncRoot>,
    id: i32,
    layer_stack: i32,
    state: Mutex<State>,
}
impl LogicalDisplay {
    pub fn new(sync_root: Arc<SyncRoot>, id: i32, layer_stack: i32,
        primary: Option<Arc<dyn DisplayDevice>>) -> Self {
        Self { sync_root, id, layer_stack, state: Mutex::new(State {
            requested_color_mode: 0,
            has_content: false, requested_minimal_post_processing: false,
            display_offset_x: 0, display_offset_y: 0, scaling_disabled: false,
            desired_specs: crate::display_service::mode::DesiredDisplayModeSpecs::default(),
            primary, primary_info: None, base_info: DisplayInfo {
                thermal_brightness_id: Some("default".to_utf16_vec()),
                ..DisplayInfo::default()
            }, info: None, override_info: None,
            dirty: false, enabled: true, in_transition: false, group_id: -1, group_name: None,
            position: -1, lead: -1, thermal_brightness_id: "default".to_utf16_vec(),
            frame_rates: None, pending_frame_rate_uids: Arc::new(Mutex::new(BTreeSet::new())),
            user_disabled_hdr_types: Arc::new(Vec::new()),
            layout_limited_refresh_rate: None, thermal_refresh_rates: Arc::new(BTreeMap::new()),
        }) }
    }
    pub fn id(&self) -> i32 { self.id }
    pub fn set_requested_color_mode(&self, color_mode: i32) {
        let _root = self.sync_root.enter(); lock(&self.state).requested_color_mode = color_mode;
    }
    pub fn requested_color_mode(&self) -> i32 {
        let _root = self.sync_root.enter(); lock(&self.state).requested_color_mode
    }
    pub(in crate::display_service) fn desired_display_mode_specs(&self) -> crate::display_service::mode::DesiredDisplayModeSpecs {
        let _root = self.sync_root.enter(); lock(&self.state).desired_specs
    }
    pub(in crate::display_service) fn set_desired_display_mode_specs(&self, specs: crate::display_service::mode::DesiredDisplayModeSpecs) {
        let _root = self.sync_root.enter(); lock(&self.state).desired_specs = specs;
    }
    pub fn layer_stack(&self) -> i32 { self.layer_stack }
    pub fn has_content(&self) -> bool {
        let _root = self.sync_root.enter(); lock(&self.state).has_content
    }
    pub fn set_has_content(&self, value: bool) {
        let _root = self.sync_root.enter(); lock(&self.state).has_content = value;
    }
    pub fn requested_minimal_post_processing(&self) -> bool {
        let _root = self.sync_root.enter(); lock(&self.state).requested_minimal_post_processing
    }
    pub fn set_requested_minimal_post_processing(&self, value: bool) {
        let _root = self.sync_root.enter(); lock(&self.state).requested_minimal_post_processing = value;
    }
    /// Configure the same primary DisplayDevice and its existing SF transaction. The early
    /// default-display branch has no mode vote, burn-in offset, scaling override or cutout.
    pub fn configure_display(&self, transaction: &mut BorrowedTransaction<'_>,
        device: &Arc<dyn DisplayDevice>, blanked: bool) -> Result<()> {
        let _root = self.sync_root.enter();
        let (enabled, desired_specs, color_mode, mpp, offset_x, offset_y, scaling_disabled, primary) = {
            let state = lock(&self.state);
            (state.enabled, state.desired_specs, state.requested_color_mode,
                state.requested_minimal_post_processing, state.display_offset_x,
                state.display_offset_y, state.scaling_disabled, state.primary.clone())
        };
        device.set_layer_stack(transaction, if blanked { -1 } else { self.layer_stack }, self.id)?;
        let reference = device.display_device_info()?;
        let device_info = lock(&reference).clone();
        device.set_display_flags(transaction, i32::from(enabled && device_info.touch != 0))?;
        let is_primary = primary.as_ref().map_or(false, |primary| std::ptr::eq(
            Arc::as_ptr(primary).cast::<()>(), Arc::as_ptr(device).cast::<()>()));
        let desired_specs = if is_primary { desired_specs } else { crate::display_service::mode::DesiredDisplayModeSpecs::default() };
        let color_mode = if is_primary { color_mode } else { 0 };
        device.set_desired_display_mode_specs(&desired_specs)?;
        device.set_requested_color_mode(color_mode)?;
        device.set_auto_low_latency_mode(mpp)?;
        device.set_game_content_type(mpp)?;
        let display_info = self.display_info()?;
        // Requests above may replace the original device info. Do not reuse
        // the earlier touch-only snapshot for the actual SF projection.
        let reference = device.display_device_info()?;
        let device_info = lock(&reference).clone();
        let layer_rect = [0, 0, display_info.logical_width, display_info.logical_height];
        let orientation = ((if device_info.flags & (1 << 1) != 0 {
            display_info.rotation
        } else { 0 }) + device_info.rotation).rem_euclid(4);
        let rotated = orientation == 1 || orientation == 3;
        let physical_width = if rotated { device_info.height } else { device_info.width };
        let physical_height = if rotated { device_info.width } else { device_info.height };
        if display_info.logical_width == 0 || display_info.logical_height == 0 {
            return Err(failure("ArithmeticException", "LogicalDisplay zero-sized projection"));
        }
        // Current Cutout is the shared uninhabited null value; a masked non-null producer
        // cannot enter this branch until that owner is implemented.
        let (width, height) = if display_info.flags & (1 << 30) != 0 || scaling_disabled {
            (display_info.logical_width, display_info.logical_height)
        } else if physical_width.wrapping_mul(display_info.logical_height)
            < physical_height.wrapping_mul(display_info.logical_width) {
            (physical_width, display_info.logical_height.wrapping_mul(physical_width)
                / display_info.logical_width)
        } else {
            (display_info.logical_width.wrapping_mul(physical_height)
                / display_info.logical_height, physical_height)
        };
        let mut left = (physical_width - width) / 2;
        let mut top = (physical_height - height) / 2;
        match orientation {
            0 => { left += offset_x; top += offset_y; }
            1 => { left += offset_y; top -= offset_x; }
            2 => { left -= offset_x; top -= offset_y; }
            _ => { left -= offset_y; top += offset_x; }
        }
        device.set_projection(transaction, orientation, layer_rect,
            [left, top, left + width, top + height])
    }
    pub fn primary_device(&self) -> Option<Arc<dyn DisplayDevice>> {
        let _root = self.sync_root.enter(); lock(&self.state).primary.clone()
    }
    /// Original getInsets().top from the physical primary record, never the
    /// logical/WindowManager override cutout. A null primary is not fake zero.
    pub(in crate::display_service) fn top_inset(&self) -> Result<i32> {
        let _root = self.sync_root.enter();
        let reference = lock(&self.state).primary_info.clone()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        let info = lock(&reference);
        if info.flags & (1 << 11) != 0 {
            if let Some(cutout) = &info.cutout {
                return Ok(cutout.0.safe_insets()[1]);
            }
        }
        Ok(0)
    }
    pub fn is_valid(&self) -> bool { self.primary_device().is_some() }
    pub fn is_dirty(&self) -> bool {
        let _root = self.sync_root.enter(); lock(&self.state).dirty
    }
    // Every original DisplayInfoProxy.set invalidates, including null->null and cache fill.
    // The mutation precedes the external invalidation, including its failure boundary.
    fn set_info(&self, info: Option<Arc<DisplayInfo>>) -> std::result::Result<(), WriteError> {
        lock(&self.state).info = info;
        native_framework::native_display_manager_global::invalidate_display_info_cache()?;
        Ok(())
    }
    pub fn display_info(&self) -> std::result::Result<Arc<DisplayInfo>, WriteError> {
        let _root = self.sync_root.enter();
        if let Some(info) = lock(&self.state).info.clone() { return Ok(info); }
        let (mut info, overrides) = { let state = lock(&self.state); (state.base_info.clone(), state.override_info.clone()) };
        if let Some(overrides) = overrides {
            info.app_width = overrides.app_width; info.app_height = overrides.app_height;
            info.smallest_nominal_app_width = overrides.smallest_nominal_app_width;
            info.smallest_nominal_app_height = overrides.smallest_nominal_app_height;
            info.largest_nominal_app_width = overrides.largest_nominal_app_width;
            info.largest_nominal_app_height = overrides.largest_nominal_app_height;
            info.logical_width = overrides.logical_width; info.logical_height = overrides.logical_height;
            info.physical_xdpi = overrides.physical_xdpi; info.physical_ydpi = overrides.physical_ydpi;
            info.rotation = overrides.rotation; info.cutout = overrides.cutout;
            info.logical_density_dpi = overrides.logical_density_dpi;
            info.rounded_corners = overrides.rounded_corners; info.shape = overrides.shape;
        }
        let info = Arc::new(info);
        self.set_info(Some(info.clone()))?;
        Ok(info)
    }
    pub fn non_override_display_info(&self) -> DisplayInfo {
        let _root = self.sync_root.enter(); lock(&self.state).base_info.clone()
    }
    pub fn set_display_info_override(&self, info: Option<&DisplayInfo>) -> Result<bool> {
        let _root = self.sync_root.enter();
        let old = lock(&self.state).override_info.clone();
        match (&old, info) {
            (None, None) => return Ok(false),
            (Some(old), Some(info)) if old.equals(info)? => return Ok(false),
            _ => {},
        }
        lock(&self.state).override_info = info.cloned();
        self.set_info(None)?;
        Ok(true)
    }
    pub fn set_primary_device(&self, primary: Option<Arc<dyn DisplayDevice>>)
        -> Result<Option<Arc<dyn DisplayDevice>>> {
        let _root = self.sync_root.enter();
        let old = {
            let mut state = lock(&self.state);
            let old = std::mem::replace(&mut state.primary, primary);
            state.primary_info = None;
            state.base_info = DisplayInfo::default();
            old
        };
        self.set_info(None)?;
        Ok(old)
    }
    pub fn swap_displays(&self, target: &Self) -> Result<()> {
        let _root = self.sync_root.enter();
        let old = target.set_primary_device(self.primary_device())?;
        self.set_primary_device(old)?;
        Ok(())
    }
    pub fn update(&self, repo: &DisplayDeviceRepository) -> Result<()> {
        let _root = self.sync_root.enter();
        let (primary, old, dirty) = {
            let state = lock(&self.state);
            (state.primary.clone(), state.primary_info.clone(), state.dirty)
        };
        let Some(primary) = primary else { return Ok(()); };
        if !repo.contains_locked(&primary) {
            self.set_primary_device(None)?;
            return Ok(());
        }
        let reference = primary.display_device_info()?;
        let value = lock(&reference).clone();
        if !dirty && old.as_ref().map(|old| Arc::ptr_eq(old, &reference)
            || lock(old).diff(&value) == 0).unwrap_or(false) { return Ok(()); }
        let masking = if value.flags & (1 << 11) != 0 {
            value.cutout.as_ref().map(|cutout| cutout.0.safe_insets()).unwrap_or([0; 4])
        } else { [0; 4] };
        let masked_width = value.width.wrapping_sub(masking[0]).wrapping_sub(masking[2]);
        let masked_height = value.height.wrapping_sub(masking[1]).wrapping_sub(masking[3]);
        let mut flags = 0;
        for (device_bit, display_bit) in [(3, 0), (2, 1), (4, 2), (6, 3), (8, 4),
            (9, 5), (12, 6), (13, 7), (14, 8), (15, 9), (16, 10), (17, 11), (19, 12)] {
            if value.flags & (1 << device_bit) != 0 { flags |= 1 << display_bit; }
        }
        {
            let mut state = lock(&self.state);
            if state.position == 1 { flags |= (1 << 13) | (1 << 3); }
            let user_disabled_hdr_types = state.user_disabled_hdr_types.clone();
            let thermal_brightness_id = Some(state.thermal_brightness_id.clone());
            // AOSP updates the existing base value, leaving fields owned by other setters alone.
            let refresh_rate_override = state.base_info.refresh_rate_override;
            state.base_info = DisplayInfo {
                app_width: masked_width, app_height: masked_height,
                logical_density_dpi: value.density_dpi, physical_xdpi: value.x_dpi,
                physical_ydpi: value.y_dpi, flags, kind: value.kind,
                owner_uid: value.owner_uid, owner_package: value.owner_package.clone(), state: value.state,
                layer_stack: self.layer_stack, display_id: self.id, display_group_id: state.group_id,
                physical_address: value.physical_address, product_info: value.product_info.clone(),
                name: value.name.clone(), unique_id: value.unique_id.clone(),
                logical_width: masked_width, logical_height: masked_height, rotation: 0,
                smallest_nominal_app_width: masked_width, smallest_nominal_app_height: masked_height,
                largest_nominal_app_width: masked_width, largest_nominal_app_height: masked_height,
                mode_id: value.mode_id, render_frame_rate: value.render_frame_rate,
                default_mode_id: value.default_mode_id, supported_modes: value.supported_modes.as_ref().clone(),
                color_mode: value.color_mode, supported_color_modes: value.supported_color_modes.as_ref().clone(),
                hdr: value.hdr.clone(), user_disabled_hdr_types,
                minimal_post_processing_supported: value.allm_supported || value.game_content_supported,
                app_vsync_offset: value.app_vsync_offset, presentation_deadline: value.presentation_deadline,
                committed_state: value.committed_state,
                remove_mode: if value.flags & ((1 << 4) | (1 << 10)) != 0 || state.position == 1 { 1 } else { 0 },
                refresh_rate_override, brightness_minimum: value.brightness_min, brightness_maximum: value.brightness_max,
                brightness_default: value.brightness_default, hdr_sdr_ratio: value.hdr_sdr_ratio,
                install_orientation: value.install_orientation, thermal_brightness_id,
                cutout: if value.flags & (1 << 11) != 0 { None } else { value.cutout.clone() },
                rounded_corners: value.rounded_corners.clone(), shape: value.shape.clone(),
                layout_limited_refresh_rate: state.layout_limited_refresh_rate.clone(),
                thermal_refresh_rates: state.thermal_refresh_rates.clone(),
            };
            // Original updateFrameRateOverrides: keep shared array identity; the temporary map
            // collects new, removed, zero-rate and changed entries using Java float comparisons.
            let mut changed = BTreeMap::new();
            if let Some(old) = &state.frame_rates {
                for entry in old.iter() { changed.insert(entry.uid, entry.frame_rate_hz); }
            }
            state.frame_rates = Some(value.frame_rate_overrides.clone());
            for entry in value.frame_rate_overrides.iter() {
                let before = changed.get(&entry.uid).copied().unwrap_or(0.0);
                if before == 0.0 || entry.frame_rate_hz != before {
                    changed.insert(entry.uid, entry.frame_rate_hz);
                } else { changed.remove(&entry.uid); }
            }
            lock(&state.pending_frame_rate_uids).extend(changed.keys().copied());
            state.primary_info = Some(reference);
        }
        self.set_info(None)?;
        lock(&self.state).dirty = false;
        Ok(())
    }
    pub fn pending_frame_rate_uids(&self) -> Arc<Mutex<BTreeSet<i32>>> {
        let _root = self.sync_root.enter(); lock(&self.state).pending_frame_rate_uids.clone()
    }
    pub fn frame_rate_overrides(&self) -> Option<Arc<Vec<Arc<FrameRateOverride>>>> {
        let _root = self.sync_root.enter(); lock(&self.state).frame_rates.clone()
    }
    pub fn clear_pending_frame_rate_uids(&self) {
        let _root = self.sync_root.enter();
        lock(&self.state).pending_frame_rate_uids = Arc::new(Mutex::new(BTreeSet::new()));
    }
    pub fn set_group_id(&self, id: i32) {
        let _root = self.sync_root.enter(); let mut state = lock(&self.state);
        if state.group_id != id { state.group_id = id; state.dirty = true; }
    }
    pub fn set_position(&self, position: i32) {
        let _root = self.sync_root.enter(); let mut state = lock(&self.state);
        if state.position != position { state.position = position; state.dirty = true; }
    }
    pub fn is_enabled(&self) -> bool {
        let _root = self.sync_root.enter(); lock(&self.state).enabled
    }
    pub fn set_enabled(&self, enabled: bool) {
        let _root = self.sync_root.enter(); lock(&self.state).enabled = enabled;
    }
    pub fn in_transition(&self) -> bool {
        let _root = self.sync_root.enter(); lock(&self.state).in_transition
    }
    pub fn set_in_transition(&self, transition: bool) {
        let _root = self.sync_root.enter(); lock(&self.state).in_transition = transition;
    }
    pub fn set_lead(&self, lead: i32) {
        let _root = self.sync_root.enter(); let mut state = lock(&self.state);
        if self.id != state.lead && self.id != lead { state.lead = lead; }
    }
    pub fn lead(&self) -> i32 { let _root = self.sync_root.enter(); lock(&self.state).lead }
    pub fn set_group_name(&self, name: Option<Vec<u16>>) {
        let _root = self.sync_root.enter(); lock(&self.state).group_name = name;
    }
    pub fn group_name(&self) -> Option<Vec<u16>> {
        let _root = self.sync_root.enter(); lock(&self.state).group_name.clone()
    }
    pub fn set_thermal_brightness_id(&self, id: Vec<u16>) {
        let _root = self.sync_root.enter(); let mut state = lock(&self.state);
        if state.thermal_brightness_id != id { state.thermal_brightness_id = id; state.dirty = true; }
    }
    pub fn set_user_disabled_hdr_types(&self, types: Arc<Vec<i32>>) -> Result<()> {
        let _root = self.sync_root.enter();
        {
            let mut state = lock(&self.state);
            if Arc::ptr_eq(&state.user_disabled_hdr_types, &types) { return Ok(()); }
            state.user_disabled_hdr_types = types.clone();
            state.base_info.user_disabled_hdr_types = types;
        }
        self.set_info(None).map_err(Into::into)
    }
    pub fn set_layout_limited_refresh_rate(&self, value: Option<Arc<RefreshRateRange>>) {
        let _root = self.sync_root.enter(); let mut state = lock(&self.state);
        let equal = match (&value, &state.layout_limited_refresh_rate) {
            (None, None) => true, (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a.as_ref() == b.as_ref(), _ => false,
        };
        if !equal { state.layout_limited_refresh_rate = value; state.dirty = true; }
    }
    pub fn set_thermal_refresh_rates(&self, value: Option<ThermalRefreshRates>) {
        let _root = self.sync_root.enter();
        let value = value.unwrap_or_else(|| Arc::new(BTreeMap::new()));
        let mut state = lock(&self.state);
        if !thermal_rates_equal(&state.thermal_refresh_rates, &value) { state.thermal_refresh_rates = value; state.dirty = true; }
    }
}
