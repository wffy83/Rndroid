// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! DisplayWindowSettings' original two-reference constructor.

use crate::window_manager::{display_content::DisplayContent, wms_instance::WindowManagerService};
use native_framework::native_display_info::DisplayInfo;
use crate::window_manager::display_window_settings_provider::{
    DisplayWindowSettingsProvider, SettingsEntry,
};
use std::io;
use std::error::Error;
use std::sync::{Arc, Mutex, Weak};

/// The same WMS and SettingsProvider objects supplied at WMS's constructor slot.
/// Later per-display operations must execute here rather than copy the provider's maps.
#[allow(dead_code)]
pub(in crate::window_manager) struct DisplayWindowSettings {
    // WMS already owns this settings object. Java's collecting back-reference becomes a
    // Weak here so failed constructors and explicit WMS release do not retain a native cycle.
    service: Weak<WindowManagerService>,
    provider: Arc<Mutex<DisplayWindowSettingsProvider>>,
}

impl DisplayWindowSettings {
    /// Original default-display short circuit precedes any provider lookup.
    pub(in crate::window_manager) fn should_show_system_decors_locked(&self, display: &DisplayContent)
        -> Result<bool, String> {
        if display.display_id_for_root() == 0 { return Ok(true); }
        let info = display.display_info_for_policy()?;
        Ok(self.settings_for_display(&info).map_err(|error| error.to_string())?
            .should_show_system_decors.unwrap_or(false))
    }

    /// DisplayContent's constructor enters the same provider, ATMS capability, TDA and
    /// DisplayRotation objects in Java order, then applies the provider's initial metrics
    /// and re-reads it for rotation settings exactly as the original method does.
    pub(in crate::window_manager) fn apply_settings_to_display_locked(&self, display: &Arc<DisplayContent>)
        -> Result<(), Box<dyn Error + Send + Sync>> {
        let info = display.display_info_for_policy()
            .map_err(|message| io::Error::new(io::ErrorKind::Other, message))?;
        let settings = self.settings_for_display(&info)?;
        let service = self.service.upgrade().ok_or_else(|| io::Error::new(
            io::ErrorKind::Other, "WMS released during DisplayWindowSettings application"))?;
        let atm = service.activity_task_manager_for_display_window_settings()?;
        let mode = Self::windowing_mode_for_settings(&settings, display, &service, &atm)?;
        display.default_task_display_area()?.set_windowing_mode(mode)?;
        let user_rotation_mode = settings.user_rotation_mode.unwrap_or(0);
        let user_rotation = settings.user_rotation.unwrap_or(0);
        let fixed_to_user_rotation = settings.fixed_to_user_rotation.unwrap_or(0);
        display.display_rotation_for_configuration()?.restore_settings(
            user_rotation_mode, user_rotation, fixed_to_user_rotation)?;
        display.apply_display_window_settings_metrics(&settings, &info)?;
        let rotation_settings = self.settings_for_display(&info)?;
        let ignore_orientation = rotation_settings.ignore_orientation_request.unwrap_or(false);
        let _ = display.set_ignore_orientation_request(ignore_orientation)?;
        display.display_rotation_for_configuration()?.reset_allow_all_rotations();
        Ok(())
    }

    pub(in crate::window_manager) fn new(
        service: &Arc<WindowManagerService>,
        provider: &Arc<Mutex<DisplayWindowSettingsProvider>>,
    ) -> Self {
        Self {
            service: Arc::downgrade(service),
            provider: Arc::clone(provider),
        }
    }

    /// applySettingsToDisplayLocked's first operation reads the same base/override XML
    /// provider retained by WMS. Keep the provider lock only around its original lookup;
    /// downstream DisplayContent/Rotation callbacks may reenter the WMS global monitor.
    #[allow(dead_code)] // Consumed by the per-display settings application suffix.
    pub(in crate::window_manager) fn settings_for_display(&self, info: &DisplayInfo)
        -> io::Result<SettingsEntry> {
        self.provider.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_settings(info)
    }

    fn windowing_mode_for_settings(settings: &SettingsEntry, display: &DisplayContent,
        service: &WindowManagerService,
        atm: &crate::native_activity_task_manager::ActivityTaskManagerAuthority)
        -> Result<i32, Box<dyn Error + Send + Sync>> {
        let mode = settings.windowing_mode;
        if mode == 5 && !atm.windowing_capabilities()?.supports_freeform_window_management {
            return Ok(1);
        }
        if mode == 0 {
            return Ok(if atm.windowing_capabilities()?.supports_freeform_window_management
                && (service.is_pc_for_display_window_settings()?
                    || display.force_desktop_mode(service)?) { 5 } else { 1 });
        }
        Ok(mode)
    }

    /// Persists the original DisplayRotation override in the existing display settings provider.
    pub(in crate::window_manager) fn set_fixed_to_user_rotation(&self, display: &DisplayContent, mode: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_handler_runtime::CallbackFailure;
        let info = display.display_info_for_policy().map_err(crate::window_manager::display_area::ordering_failure)?;
        let mut provider = self.provider.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut settings = provider.get_override_settings(&info).map_err(CallbackFailure::new)?;
        settings.fixed_to_user_rotation = Some(mode);
        provider.update_override_settings(&info, &settings).map_err(CallbackFailure::new)
    }

    fn windowing_mode_locked(&self, display: &DisplayContent)
        -> Result<i32, native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_handler_runtime::CallbackFailure;
        let info = display.display_info_for_policy().map_err(crate::window_manager::display_area::ordering_failure)?;
        let settings = self.settings_for_display(&info).map_err(CallbackFailure::new)?;
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let atm = service.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?;
        Self::windowing_mode_for_settings(&settings, display, &service, &atm)
            .map_err(CallbackFailure::from_boxed)
    }

    /// Original post-feature settings update. A changed mode performs the second original
    /// provider/policy read before assigning the real default TaskDisplayArea configuration.
    pub(in crate::window_manager) fn update_settings_for_display(&self, display: &DisplayContent)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        let area = display.default_task_display_area().map_err(crate::window_manager::display_area::ordering_failure)?;
        if area.configuration_pair().map_err(crate::window_manager::display_area::ordering_failure)?
            .0.window.windowing_mode != self.windowing_mode_locked(display)? {
            area.set_windowing_mode(self.windowing_mode_locked(display)?)?;
            return Ok(true);
        }
        Ok(false)
    }

    /// The original `getWindowingModeLocked(SettingsEntry, DisplayContent)` branch. The
    /// booleans are read from the retained ATMS/WMS/DC owners at the caller's exact slot;
    /// no product-specific freeform assumption is baked into this settings authority.
    #[allow(dead_code)] // Consumed by applySettingsToDisplayLocked after provider lookup.
    pub(in crate::window_manager) fn resolved_windowing_mode(settings: &SettingsEntry,
        supports_freeform: bool, is_pc: bool, force_desktop_mode: bool) -> i32 {
        const UNDEFINED: i32 = 0;
        const FULLSCREEN: i32 = 1;
        const FREEFORM: i32 = 5;
        let mode = settings.windowing_mode;
        if mode == FREEFORM && !supports_freeform { return FULLSCREEN; }
        if mode == UNDEFINED {
            if supports_freeform && (is_pc || force_desktop_mode) { FREEFORM }
            else { FULLSCREEN }
        } else { mode }
    }
}
