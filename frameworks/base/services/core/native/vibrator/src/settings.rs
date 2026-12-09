// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original VibrationSettings constructor, configuration and settings-update/listener path.
//! Registration in onSystemReady (AM UID, Power, Audio, virtual-device, broadcasts and content
//! observers) is not yet implemented; this is not a ready/published VibratorManagerService.
#![allow(missing_docs)]
#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

use native_framework::native_content_settings_client::NativeSettingsIntClient;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::Handler;
use native_monitor_client::Monitor;
use native_package_manager_internal_client::PackageManagerInternal;
use crate::native_power::PowerManagerInternal;
use crate::native_vibration::CallerInfo;
use native_framework::native_vibration_config::{usage, VibrationConfig};
use native_framework::native_vibration_effect::{self as effect, VibrationEffect};
use std::{collections::{BTreeMap, HashSet}, sync::{Arc, Mutex, MutexGuard}};
#[allow(dead_code)] // Shared generated IDs also serve the enclosing Service constructor.
mod ids { include!(concat!(env!("OUT_DIR"), "/vibration_settings_resource_ids.rs")); }
#[cfg(not(native_services_image))]
mod settings_exception;
#[cfg(native_services_image)]
use crate::vibrator_controller::settings_exception;
pub mod device_vibration_effect_adapter;
pub mod input_device_delegate;
pub type Failure = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Failure>;
pub type Listener = Arc<dyn Fn() -> Result<()> + Send + Sync>;
fn same_listener(left: &Listener, right: &Listener) -> bool {
    // The service's original method-reference listener has Object identity equality, not
    // Rust trait-vtable identity (which may differ for the same retained object).
    std::ptr::eq(Arc::as_ptr(left) as *const (), Arc::as_ptr(right) as *const ())
}

struct SettingsContentObserver { _handler: Handler }
#[derive(Default)]
struct MyUidObserver { _proc_states: BTreeMap<i32, i32> }
struct SettingsBroadcastReceiver;
#[derive(Default)]
struct VirtualDeviceListener { _displays: HashSet<i32>, _apps: HashSet<i32> }
#[derive(Default)]
struct State {
    // Null until onSystemReady assigns its original LocalServices lookup, AFTER Audio/ringer
    // lookup succeeds. Never fetch Power here or lazily in the SCREEN_OFF policy.
    power_manager: Option<Arc<PowerManagerInternal>>,
    vibrate_input_devices: bool,
    vibrate_on: bool,
    current_intensities: BTreeMap<i32, i32>,
    // Original AudioManager is null until onSystemReady; constructor updateRingerMode selects 0.
    ringer_mode: i32,
    listeners: Vec<Listener>,
}
pub struct VibrationSettings {
    _context: NativeApplicationContext,
    config: VibrationConfig,
    settings: NativeSettingsIntClient,
    monitor: Monitor,
    state: Mutex<State>,
    _setting_observer: SettingsContentObserver,
    _uid_observer: MyUidObserver,
    _setting_receiver: SettingsBroadcastReceiver,
    _virtual_listener: VirtualDeviceListener,
    system_ui_package: Vec<u16>,
    fallback_effects: BTreeMap<i32, Option<VibrationEffect>>,
}
impl VibrationSettings {
    pub fn new(context: NativeApplicationContext, handler: Handler, settings: NativeSettingsIntClient)
        -> Result<Arc<Self>> {
        // Delegating constructor evaluates VibrationConfig before constructing callbacks.
        let config = VibrationConfig::new(context.context_resources()?.as_ref())?;
        let monitor = Monitor::new();
        let state = Mutex::new(State::default());
        let setting_observer = SettingsContentObserver { _handler: handler };
        let uid_observer = MyUidObserver::default();
        let setting_receiver = SettingsBroadcastReceiver;
        let virtual_listener = VirtualDeviceListener::default();
        let pm = PackageManagerInternal::get().ok_or_else(|| settings_exception::null_pointer(
            "VibrationSettings PackageManagerInternal is null"))?;
        let component = pm.system_ui_service_component()?.ok_or_else(|| settings_exception::null_pointer(
            "PackageManagerInternal.getSystemUiServiceComponent() returned null"))?;
        let system_ui_package = component.package_utf16().to_vec();
        // Each original call obtains Context.getResources again; do not freeze a ResourcesImpl.
        let read_effect = |id| -> Result<Option<VibrationEffect>> {
            let timings: Vec<i64> = context.context_resources()?
                .ok_or_else(native_framework::native_context_sdk::null_pointer_failure)?
                .int_array(id)?.into_iter().map(i64::from).collect();
            Ok(match timings.len() {
                0 => None,
                1 => Some(VibrationEffect::one_shot_default(timings[0])?),
                _ => Some(VibrationEffect::waveform_off_on(&timings)?),
            })
        };
        let click = read_effect(ids::CONFIG_VIRTUALKEYVIBEPATTERN)?;
        let double_click = read_effect(ids::CONFIG_DOUBLECLICKVIBEPATTERN)?;
        let heavy_click = read_effect(ids::CONFIG_LONGPRESSVIBEPATTERN)?;
        let tick = read_effect(ids::CONFIG_CLOCKTICKVIBEPATTERN)?;
        let fallback_effects = BTreeMap::from([
            (effect::CLICK, click), (effect::DOUBLE_CLICK, double_click),
            (effect::TICK, tick), (effect::HEAVY_CLICK, heavy_click),
            (effect::TEXTURE_TICK, Some(VibrationEffect::prebaked_tick_without_fallback())),
        ]);
        let owner = Arc::new(Self { _context: context, config, settings,
            monitor, state,
            _setting_observer: setting_observer, _uid_observer: uid_observer,
            _setting_receiver: setting_receiver, _virtual_listener: virtual_listener,
            system_ui_package, fallback_effects });
        owner.update_settings()?;
        // Original updateRingerMode's constructor-only null AudioManager branch.
        {
            let _monitor = owner.monitor.enter();
            owner.state().ringer_mode = 0;
        }
        owner.notify_listeners()?;
        Ok(owner)
    }
    fn state(&self) -> MutexGuard<'_, State> { self.state.lock().unwrap_or_else(|error| error.into_inner()) }
    fn read(&self, name: &str, fallback: i32) -> Result<i32> {
        // USER_CURRENT is resolved by the actual Settings provider, not by a private user cache.
        Ok(self.settings.system_for_user(name, fallback, -2)?)
    }
    pub fn default_intensity(&self, usage: i32) -> i32 { self.config.default_vibration_intensity(usage) }
    pub fn current_intensity(&self, usage: i32) -> i32 {
        let fallback = self.default_intensity(usage);
        let _monitor = self.monitor.enter();
        self.state().current_intensities.get(&usage).copied().unwrap_or(fallback)
    }
    pub fn ramp_step_duration_ms(&self) -> i32 { self.config.ramp_step_duration_ms() }
    pub fn ramp_down_duration_ms(&self) -> i32 { self.config.ramp_down_duration_ms() }
    pub fn fallback_effect(&self, id: i32) -> Option<&VibrationEffect> { self.fallback_effects.get(&id).and_then(Option::as_ref) }
    pub fn system_ui_package(&self) -> &[u16] { &self.system_ui_package }
    pub fn should_vibrate_input_devices(&self) -> bool { self.state().vibrate_input_devices }

    /// Original screen-off policy. The local Power reference is copied under Settings.mLock;
    /// the external query and logging happen after releasing that lock, as in AOSP.
    pub fn should_cancel_vibration_on_screen_off(&self, caller: &CallerInfo,
        vibration_start_uptime_millis: i64) -> Result<bool> {
        let power = { let _monitor = self.monitor.enter(); self.state().power_manager.clone() };
        if let Some(power) = power {
            let sleep = power.get_last_go_to_sleep()?;
            if sleep.go_to_sleep_uptime_millis < vibration_start_uptime_millis
                || matches!(sleep.go_to_sleep_reason, 9 | 2) {
                native_framework::native_log_output::debug_record(native_framework::native_log_output::SYSTEM, "VibrationSettings",
                    &format!("Ignoring screen off event triggered at uptime {} for reason {}",
                        sleep.go_to_sleep_uptime_millis,
                        native_framework::native_power_manager_client::sleep_reason_to_string(sleep.go_to_sleep_reason)));
                return Ok(false);
            }
        }
        if !matches!(caller.attributes().usage(), usage::TOUCH | usage::ACCESSIBILITY
            | usage::PHYSICAL_EMULATION | usage::HARDWARE_FEEDBACK) {
            return Ok(true);
        }
        Ok(caller.uid() != 1000 && caller.uid() != 0
            && caller.op_package() != Some(self.system_ui_package.as_slice()))
    }
    fn update_settings(&self) -> Result<()> {
        fn intensity(value: i32, fallback: i32) -> i32 { if (0..=3).contains(&value) { value } else { fallback } }
        fn positive(value: i32, fallback: i32) -> i32 { if value == 0 { fallback } else { intensity(value, fallback) } }
        let _monitor = self.monitor.enter();
        // Only the reentrant original monitor spans Settings calls, never a Rust data borrow.
        let input = self.read("vibrate_input_devices", 0)? > 0;
        self.state().vibrate_input_devices = input;
        let on = self.read("vibrate_on", 1)? > 0;
        self.state().vibrate_on = on;
        let alarm = intensity(self.read("alarm_vibration_intensity", -1)?, self.default_intensity(usage::ALARM));
        let default_haptic = self.default_intensity(usage::TOUCH);
        let haptic = intensity(self.read("haptic_feedback_intensity", -1)?, default_haptic);
        let positive_haptic = positive(haptic, default_haptic);
        let hardware = intensity(self.read("hardware_haptic_feedback_intensity", -1)?, positive_haptic);
        let media = intensity(self.read("media_vibration_intensity", -1)?, self.default_intensity(usage::MEDIA));
        let default_notification = self.default_intensity(usage::NOTIFICATION);
        let notification = intensity(self.read("notification_vibration_intensity", -1)?, default_notification);
        let positive_notification = positive(notification, default_notification);
        let ring = intensity(self.read("ring_vibration_intensity", -1)?, self.default_intensity(usage::RINGTONE));
        {
            let mut state = self.state();
            let values = &mut state.current_intensities;
            values.clear();
            values.insert(usage::ALARM, alarm); values.insert(usage::NOTIFICATION, notification);
            values.insert(usage::MEDIA, media); values.insert(usage::UNKNOWN, media);
            values.insert(usage::RINGTONE, ring); values.insert(usage::COMMUNICATION_REQUEST, positive_notification);
            values.insert(usage::HARDWARE_FEEDBACK, hardware); values.insert(usage::PHYSICAL_EMULATION, hardware);
        }
        // This last provider call occurs AFTER the map's partial update, as in AOSP.
        let haptic_enabled = self.read("haptic_feedback_enabled", 0)? != 0;
        let mut state = self.state();
        state.current_intensities.insert(usage::TOUCH, if haptic_enabled { haptic } else { 0 });
        state.current_intensities.insert(usage::ACCESSIBILITY, positive_haptic);
        Ok(())
    }
    /// SettingsContentObserver.onChange, not onSystemReady or a substitute registration.
    pub fn on_settings_change(&self) -> Result<()> {
        self.update_settings()?;
        self.notify_listeners()
    }
    pub fn add_listener(&self, listener: Listener) {
        let _monitor = self.monitor.enter();
        let mut state = self.state();
        if !state.listeners.iter().any(|value| same_listener(value, &listener)) { state.listeners.push(listener); }
    }
    pub fn remove_listener(&self, listener: &Listener) {
        let _monitor = self.monitor.enter();
        let mut state = self.state();
        if let Some(index) = state.listeners.iter().position(|value| same_listener(value, listener)) { state.listeners.remove(index); }
    }
    fn notify_listeners(&self) -> Result<()> {
        let listeners = { let _monitor = self.monitor.enter(); self.state().listeners.clone() };
        for listener in listeners { listener()?; }
        Ok(())
    }
}

/// Original VibrationScaler constructor. Playback/adaptation operations are not supplied yet.
pub struct VibrationScaler {
    _settings: Arc<VibrationSettings>,
    _default_amplitude: i32,
    _scale_levels: BTreeMap<i32, f32>,
}
impl VibrationScaler {
    pub fn new(context: &NativeApplicationContext, settings: Arc<VibrationSettings>) -> Result<Self> {
        let default_amplitude = context.context_resources()?
            .ok_or_else(native_framework::native_context_sdk::null_pointer_failure)?
            .integer(ids::CONFIG_DEFAULTVIBRATIONAMPLITUDE)?;
        Ok(Self { _settings: settings, _default_amplitude: default_amplitude,
            _scale_levels: BTreeMap::from([(-2, 0.6), (-1, 0.8), (0, 1.0), (1, 1.2), (2, 1.4)]) })
    }
}
