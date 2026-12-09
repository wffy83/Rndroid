// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/power/batterysaver/BatterySaverPolicy.java
// Copyright (C) 2017 The Android Open Source Project

//! BatterySaverPolicy's own policy storage and constructor dependencies.
//! The Controller/observer transition wiring is separate from these storage operations.
use crate::native_power::{battery_saving_stats::BatterySavingStats, BatterySaverPolicy, PowerError, PowerSaveState};
use native_framework::native_background_thread::BackgroundThread;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::Handler;
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex, Weak};

#[path = "battery_saver_policy_ready.rs"]
mod ready;

struct Policies {
    default_full: BatterySaverPolicy,
    default_adaptive: BatterySaverPolicy,
    full: BatterySaverPolicy,
    adaptive: BatterySaverPolicy,
    effective: BatterySaverPolicy,
    level: i32,
    accessibility_enabled: bool,
    automotive_projection_active: bool,
    event_log_keys: Option<String>,
    // PMS retains Controller, which retains this Policy. The private back edge is
    // weak to avoid a native reference cycle; neither object escapes the PMS lifetime.
    controllers: Vec<Weak<crate::native_power::battery_saver_controller::BatterySaverController>>,
    settings: Option<String>,
    device_specific_settings: Option<String>,
    last_properties: Option<native_device_config_read::NativeDeviceConfigProperties>,
}

pub(in crate::native_power) struct BatterySaverPolicyOwner {
    // Both ContentObserver and mHandler use this same shared android.bg Handler.
    // No observer is registered by the constructor.
    _handler: Handler,
    _context: NativeApplicationContext,
    lock: Arc<Monitor>,
    _stats: Arc<BatterySavingStats>,
    policies: Mutex<Policies>,
    settings_client: once_cell::sync::OnceCell<native_framework::native_content_settings_client::NativePowerSettingsClient>,
    config: once_cell::sync::OnceCell<native_device_config_system_server::SystemServerDeviceConfig>,
    observer: once_cell::sync::OnceCell<Arc<native_framework::native_content_runtime::NativeContentObserverTransport>>,
}

impl BatterySaverPolicyOwner {
    pub(in crate::native_power) fn new(lock: Arc<Monitor>, context: NativeApplicationContext, stats: Arc<BatterySavingStats>)
        -> Result<Arc<Self>, PowerError> {
        let background = BackgroundThread::process_shared()
            .map_err(|error| PowerError::Construction(
                native_framework::native_handler_runtime::CallbackFailure::new(error)))?;
        Ok(Arc::new(Self {
            _handler: background.handler(),
            _context: context,
            lock,
            _stats: stats,
            settings_client: once_cell::sync::OnceCell::new(),
            config: once_cell::sync::OnceCell::new(),
            observer: once_cell::sync::OnceCell::new(),
            policies: Mutex::new(Policies {
                default_full: BatterySaverPolicy::default(),
                default_adaptive: BatterySaverPolicy::off(),
                full: BatterySaverPolicy::default(),
                adaptive: BatterySaverPolicy::off(),
                effective: BatterySaverPolicy::off(), level: 0,
                accessibility_enabled: false, automotive_projection_active: false,
                event_log_keys: None,
                controllers: Vec::new(),
                settings: None, device_specific_settings: None, last_properties: None,
            }),
        }))
    }

    pub(in crate::native_power) fn add_controller(&self, controller: &Arc<crate::native_power::battery_saver_controller::BatterySaverController>) {
        let _lock = self.lock.enter();
        self.policies.lock().unwrap_or_else(|error| error.into_inner())
            .controllers.push(Arc::downgrade(controller));
    }

    pub(in crate::native_power) fn full(&self) -> BatterySaverPolicy {
        let _lock = self.lock.enter();
        self.policies.lock().unwrap_or_else(|error| error.into_inner()).full.clone()
    }

    pub(in crate::native_power) fn event_log_string(&self) -> Option<String> {
        let _lock = self.lock.enter();
        self.policies.lock().unwrap_or_else(|error| error.into_inner()).event_log_keys.clone()
    }

    pub(in crate::native_power) fn power_save_state(&self, service: i32) -> PowerSaveState {
        let _lock = self.lock.enter();
        let policies = self.policies.lock().unwrap_or_else(|error| error.into_inner());
        let policy = &policies.effective;
        let mut result = native_framework::native_power_manager_values::power_save_state::Builder::new();
        result.set_global_battery_saver_enabled(policy.advertise_is_enabled);
        let enabled = match service {
            1 => { result.set_location_mode(policy.location_mode); policy.advertise_is_enabled || policy.location_mode != 0 },
            2 => policy.disable_vibration, 3 => policy.disable_animation,
            4 => policy.defer_full_backup, 5 => policy.defer_key_value_backup, 6 => policy.enable_firewall,
            7 => { result.set_brightness_factor(policy.adjust_brightness_factor); policy.enable_brightness_adjustment },
            8 => { result.set_sound_trigger_mode(policy.sound_trigger_mode); policy.advertise_is_enabled || policy.sound_trigger_mode != 0 },
            10 => policy.enable_data_saver, 11 => policy.force_all_apps_standby,
            12 => policy.force_background_check, 13 => policy.disable_optional_sensors,
            14 => policy.disable_aod, 15 => policy.enable_quick_doze, 16 => policy.enable_night_mode,
            _ => policy.advertise_is_enabled,
        };
        result.set_battery_saver_enabled(enabled).build()
    }

    pub(in crate::native_power) fn set_level(&self, level: i32) -> Result<bool, PowerError> {
        let _lock = self.lock.enter();
        {
            let mut policies = self.policies.lock().unwrap_or_else(|error| error.into_inner());
            if policies.level == level { return Ok(false); }
            if policies.level == 2 { policies.full = policies.default_full.clone(); }
            if !(0..=2).contains(&level) {
                drop(policies);
                native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, "BatterySaverPolicy",
                    &format!("setPolicyLevel invalid level given: {level}"), None);
                return Ok(false);
            }
            policies.level = level;
        }
        self.update_dependencies()?;
        Ok(true)
    }

    fn update_dependencies(&self) -> Result<(), PowerError> {
        let mut raw = {
            let policies = self.policies.lock().unwrap_or_else(|error| error.into_inner());
            match policies.level { 2 => policies.full.clone(), 1 => policies.adaptive.clone(), _ => BatterySaverPolicy::off() }
        };
        native_framework::native_power_manager_client::invalidate_power_save_mode_caches()
            .map_err(|error| PowerError::Construction(
                native_framework::native_property_invalidated_cache::property_write_failure(error)))?;
        let mut policies = self.policies.lock().unwrap_or_else(|error| error.into_inner());
        if policies.automotive_projection_active && raw.location_mode != 0 && raw.location_mode != 3 { raw.location_mode = 3; }
        raw.disable_vibration &= !policies.accessibility_enabled;
        raw.enable_night_mode &= !policies.automotive_projection_active;
        policies.effective = raw;
        let p = &policies.effective;
        let mut keys = String::new();
        for (enabled, key) in [(p.force_all_apps_standby, 'A'), (p.force_background_check, 'B'),
            (p.disable_vibration, 'v'), (p.disable_animation, 'a')] { if enabled { keys.push(key); } }
        keys.push_str(&p.sound_trigger_mode.to_string());
        for (enabled, key) in [(p.defer_full_backup, 'F'), (p.defer_key_value_backup, 'K'),
            (p.enable_firewall, 'f'), (p.enable_data_saver, 'd'), (p.enable_brightness_adjustment, 'b'),
            (p.disable_launch_boost, 'l'), (p.disable_optional_sensors, 'S'), (p.disable_aod, 'o'),
            (p.enable_quick_doze, 'q')] { if enabled { keys.push(key); } }
        keys.push_str(&p.location_mode.to_string());
        policies.event_log_keys = Some(keys);
        Ok(())
    }

    pub(in crate::native_power) fn replace_full(&self, policy: BatterySaverPolicy) -> Result<bool, PowerError> {
        let _lock = self.lock.enter();
        let mut policies = self.policies.lock().unwrap_or_else(|error| error.into_inner());
        if policies.full == policy { return Ok(false); }
        policies.full = policy;
        let active = policies.level == 2;
        drop(policies);
        if active { self.update_dependencies()?; }
        Ok(active)
    }

    pub(in crate::native_power) fn replace_adaptive(&self, policy: BatterySaverPolicy) -> Result<bool, PowerError> {
        let _lock = self.lock.enter();
        let mut policies = self.policies.lock().unwrap_or_else(|error| error.into_inner());
        if policies.adaptive == policy { return Ok(false); }
        policies.adaptive = policy;
        let active = policies.level == 1;
        drop(policies);
        if active { self.update_dependencies()?; }
        Ok(active)
    }
}
