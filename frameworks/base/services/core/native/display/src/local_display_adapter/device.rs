// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original LocalDisplayDevice construction, configuration and DeviceInfo cache. Power-state
//! application lives in power_state; SF display modes are not screen power state.
use super::{BacklightAdapter, DeviceProperties, NullMode};
use crate::display_service::{display_adapter::DisplayAdapter, display_device::{DisplayDevice, ProjectionState},
    display_device_config::{DisplayDeviceConfig, Result}};
use binder::SpIBinder;
use native_framework::native_activity_thread_runtime::NativeSystemActivityThread;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_local_services::LocalService;
use native_framework::native_surface_control_client::{DynamicDisplayInfo, StaticDisplayInfo, ModeSpecs};
use std::sync::{Arc, Weak, Mutex, MutexGuard};

pub(super) fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
/// Original adapter mOverlayContext. The supplier is the SAME system ActivityThread, whose
/// display-0 cache was created before DMS. No new Context, Handler or Resources is manufactured.
pub(super) struct OverlayContext {
    activity_thread: Arc<NativeSystemActivityThread>,
    context: Mutex<Option<NativeApplicationContext>>,
}
impl OverlayContext {
    pub fn new(activity_thread: Arc<NativeSystemActivityThread>) -> Self {
        Self { activity_thread, context: Mutex::new(None) }
    }
    pub fn get(&self) -> Result<NativeApplicationContext> {
        if let Some(context) = lock(&self.context).clone() { return Ok(context); }
        // No Rust mutex/borrow spans the original ActivityThread synchronized getter.
        let context = self.activity_thread.system_ui_context(0)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::Other, error))?;
        *lock(&self.context) = Some(context.clone());
        Ok(context)
    }
}
pub struct LocalDisplayDevice {
    self_reference: Weak<Self>,
    pub(super) adapter: Arc<DisplayAdapter>,
    pub(super) overlay: Arc<OverlayContext>,
    pub(super) token: SpIBinder,
    pub(super) unique_id: String,
    pub physical_id: i64,
    pub first: bool,
    pub(super) properties: Mutex<DeviceProperties>,
    pub(super) info: Mutex<Option<crate::display_service::display_device_info::InfoReference>>,
    last_logged_info: Mutex<Option<crate::display_service::display_device_info::InfoReference>>,
    projection: Mutex<ProjectionState>,
    pub(super) state: Mutex<PowerState>,
    // Retain the actual nullable LocalService reference. Its future control operations require
    // the SidekickInternal owner's protocol; storing it does not execute or fake those calls.
    pub(super) sidekick: Option<LocalService>,
    pub(super) backlight: BacklightAdapter,
    config: Mutex<Option<Arc<DisplayDeviceConfig>>>,
    pub active_sf_mode_at_start: i32,
    boot_modes: bool,
}
pub(super) struct PowerState {
    pub state: i32, pub committed: i32, pub hdr_sdr_ratio: f32,
    pub brightness: f32, pub sdr_brightness: f32, pub sidekick_active: bool,
    pub allm_requested: bool, pub game_content_requested: bool,
}
impl LocalDisplayDevice {
    // Original constructor inputs plus explicit outer adapter/overlay-owner references.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(adapter: Arc<DisplayAdapter>, overlay: Arc<OverlayContext>, token: SpIBinder,
        physical_id: i64, info: Arc<StaticDisplayInfo>, dynamic: &DynamicDisplayInfo,
        specs: Option<&ModeSpecs>, first: bool, boot_modes: bool) -> Result<Arc<Self>> {
        let mut properties = DeviceProperties::default();
        // update/traversal first, then nullable Sidekick lookup, then Backlight construction.
        // Exceptions do not retract already-enqueued traversals or consume display-mode IDs twice.
        properties.update(info, dynamic, specs, boot_modes, || adapter.send_traversal_request())?;
        let sidekick = LocalService::get("android.hardware.sidekick.SidekickInternal");
        let backlight = BacklightAdapter::new(token.clone(), first)?;
        Ok(Arc::new_cyclic(|self_reference| Self { self_reference: self_reference.clone(),
            adapter, overlay, token, unique_id: format!("local:{physical_id}"),
            physical_id, first, properties: Mutex::new(properties), info: Mutex::new(None), last_logged_info: Mutex::new(None),
            projection: Mutex::new(ProjectionState::default()),
            state: Mutex::new(PowerState { state: 0, committed: 0, hdr_sdr_ratio: f32::NAN,
                brightness: f32::NAN, sdr_brightness: f32::NAN, sidekick_active: false,
                allm_requested: false, game_content_requested: false }), sidekick,
            backlight, config: Mutex::new(None),
            active_sf_mode_at_start: dynamic.fields().active_mode, boot_modes }))
    }
    /// Caller remains on the original SyncRoot across lazy loading; short data borrows end
    /// before resource/ActivityThread calls, preserving possible same-thread monitor reentry.
    pub fn display_device_config(&self) -> Result<Arc<DisplayDeviceConfig>> {
        let _guard = self.adapter.sync_root.enter();
        if let Some(config) = lock(&self.config).clone() { return Ok(config); }
        let config = Arc::new(DisplayDeviceConfig::create(self.overlay.get()?, self.physical_id, self.first)?);
        *lock(&self.config) = Some(config.clone());
        self.backlight.set_force_surface_control(config.force_surface_control_brightness());
        Ok(config)
    }
    pub fn logical_density(&self) -> Result<i32> {
        let _guard = self.adapter.sync_root.enter();
        let config = self.display_device_config()?;
        let properties = lock(&self.properties);
        let density = properties.static_info.as_ref().ok_or(NullMode("static display info"))?.fields.density;
        let mode = properties.modes.active_sf_mode.as_ref().ok_or(NullMode("active SF mode"))?;
        Ok(config.density(mode.fields.width, mode.fields.height, density))
    }
}
impl DisplayDevice for LocalDisplayDevice {
    fn set_desired_display_mode_specs(&self, specs: &crate::display_service::mode::DesiredDisplayModeSpecs) -> Result<()> {
        let _root = self.adapter.sync_root.enter();
        if specs.base_mode_id == 0 { return Ok(()); }
        let sf_mode = {
            let properties = lock(&self.properties);
            properties.modes.sf_id(specs.base_mode_id, properties.modes.default_group)
        };
        if sf_mode < 0 {
            super::warn(&format!("Ignoring request for invalid base mode id {}", specs.base_mode_id));
            self.invalidate_info();
            self.adapter.send_device_event(self.self_reference.upgrade().expect("live local display"),
                crate::display_service::display_adapter::CHANGED);
            return Ok(());
        }
        {
            let mut properties = lock(&self.properties);
            let modes = &mut properties.modes;
            if !modes.specs_invalid && modes.base_id == specs.base_mode_id
                && modes.allow_group_switching == specs.allow_group_switching
                && modes.primary == specs.primary && modes.app_request == specs.app_request {
                return Ok(());
            }
            modes.specs_invalid = false;
            modes.base_id = specs.base_mode_id;
            modes.allow_group_switching = specs.allow_group_switching;
            modes.primary = specs.primary;
            modes.app_request = specs.app_request;
        }
        let request = ModeSpecs { default_mode: sf_mode, allow_group_switching: specs.allow_group_switching,
            primary_physical_min: specs.primary[0], primary_physical_max: specs.primary[1],
            primary_render_min: specs.primary[2], primary_render_max: specs.primary[3],
            app_physical_min: specs.app_request[0], app_physical_max: specs.app_request[1],
            app_render_min: specs.app_request[2], app_render_max: specs.app_request[3] };
        let owner = self.self_reference.upgrade().expect("live local display");
        self.adapter.post_work(move || {
            // Deliberately outside SyncRoot: the original synchronous libgui call may block.
            native_framework::native_surface_control_client::set_desired_display_mode_specs(&owner.token, &request);
            Ok(())
        })?;
        Ok(())
    }
    fn set_requested_color_mode(&self, mode: i32) -> Result<()> {
        let _root = self.adapter.sync_root.enter();
        {
            let mut properties = lock(&self.properties);
            if properties.active_color_mode == mode { return Ok(()); }
            if !properties.color_modes.contains(&mode) {
                super::warn(&format!("Unable to find color mode {mode}, ignoring request."));
                return Ok(());
            }
            properties.active_color_mode = mode;
        }
        let owner = self.self_reference.upgrade().expect("live local display");
        self.adapter.post_work(move || {
            native_framework::native_surface_control_client::set_active_color_mode(&owner.token, mode);
            let _root = owner.adapter.sync_root.enter();
            owner.invalidate_info();
            owner.adapter.send_device_event(owner.clone(), crate::display_service::display_adapter::CHANGED);
            Ok(())
        })?;
        Ok(())
    }
    fn set_auto_low_latency_mode(&self, on: bool) -> Result<()> {
        let _root = self.adapter.sync_root.enter();
        {
            let mut state = lock(&self.state);
            if state.allm_requested == on { return Ok(()); }
            state.allm_requested = on;
        }
        if !lock(&self.properties).allm_supported {
            native_framework::native_log_output::debug_record(3, "LocalDisplayAdapter",
                "Unable to set ALLM because the connected display does not support ALLM.");
            return Ok(());
        }
        native_framework::native_surface_control_client::set_auto_low_latency_mode(&self.token, on);
        Ok(())
    }
    fn set_game_content_type(&self, on: bool) -> Result<()> {
        let _root = self.adapter.sync_root.enter();
        {
            let mut state = lock(&self.state);
            if state.game_content_requested == on { return Ok(()); }
            state.game_content_requested = on;
        }
        native_framework::native_surface_control_client::set_game_content_type(&self.token, on);
        Ok(())
    }
    fn projection_state(&self) -> &Mutex<ProjectionState> { &self.projection }
    fn request_display_state(self: Arc<Self>, state: i32, brightness: f32, sdr: f32)
        -> Result<Option<crate::display_service::display_device::DisplayStateWork>> {
        self.request_power_state(state, brightness, sdr)
    }
    fn system_preferred_mode(&self) -> Option<Arc<native_framework::native_display_mode::Mode>> {
        let _root = self.adapter.sync_root.enter();
        let properties = lock(&self.properties);
        properties.modes.supported.get(&properties.modes.system_preferred_id).cloned()
    }
    fn set_user_preferred_mode(self: Arc<Self>, mode: Option<Arc<native_framework::native_display_mode::Mode>>) -> Result<()> {
        let _root = self.adapter.sync_root.enter();
        let changed = {
            let mut properties = lock(&self.properties); let modes = &mut properties.modes;
            let previous = modes.preferred_id();
            modes.user_preferred = mode.clone();
            if mode.is_none() && modes.system_preferred_id != -1 { modes.default_id = modes.system_preferred_id; }
            if let Some(mode) = &mode {
                if mode.refresh_rate() != 0.0 || (mode.width() != -1 && mode.height() != -1) {
                    if let Some(matching) = modes.supported.values().find(|value|
                        value.matches_if_valid(mode.width(), mode.height(), mode.refresh_rate())).cloned() {
                        modes.user_preferred = Some(matching);
                    }
                }
            }
            modes.user_preferred_id = modes.user_preferred.as_ref().and_then(|preferred|
                modes.supported.values().find(|value| preferred.matches(value.width(), value.height(), value.refresh_rate())))
                .map_or(-1, |value| value.id());
            previous != modes.preferred_id()
        };
        if !changed { return Ok(()); }
        self.invalidate_info();
        self.adapter.send_device_event(self.clone(), crate::display_service::display_adapter::CHANGED);
        if !self.boot_modes { return Ok(()); }
        // Short storage borrows end before entering libgui/Binder; SyncRoot remains held.
        let boot_mode = {
            let properties = lock(&self.properties); let modes = &properties.modes;
            if modes.user_preferred_id == -1 { None } else {
                Some(modes.sf_id(modes.user_preferred.as_ref().ok_or(NullMode("user preferred mode"))?.id(), modes.default_group))
            }
        };
        match boot_mode {
            Some(mode) => native_framework::native_surface_control_client::set_boot_display_mode(&self.token, mode),
            None => native_framework::native_surface_control_client::clear_boot_display_mode(&self.token),
        }
        Ok(())
    }
    fn debug_last_logged_info(&self) -> &Mutex<Option<crate::display_service::display_device_info::InfoReference>> { &self.last_logged_info }
    fn unique_id(&self) -> &str { &self.unique_id }
    fn display_token(&self) -> Option<&SpIBinder> { Some(&self.token) }
    fn has_stable_unique_id(&self) -> bool { true }
    fn display_device_info(&self) -> Result<crate::display_service::display_device_info::InfoReference> { self.info() }
    fn display_device_config(&self) -> Result<Arc<DisplayDeviceConfig>> { LocalDisplayDevice::display_device_config(self) }
    fn apply_pending_info_changes(&self) {
        let _guard = self.adapter.sync_root.enter();
        let mut properties = lock(&self.properties);
        if properties.have_pending_changes { self.invalidate_info(); properties.have_pending_changes = false; }
    }
}
