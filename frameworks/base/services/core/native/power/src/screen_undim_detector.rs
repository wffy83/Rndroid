// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/power/ScreenUndimDetector.java
// Copyright (C) 2020 The Android Open Source Project

//! Original ScreenUndimDetector, with its Context-created WakeLock and MAIN
//! DeviceConfig/user-activity/policy callbacks on the same retained owner.
use crate::native_power::PowerError;
use native_device_config_read::DeviceConfigInterface;
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::{Handler, HandlerExecutor};
use native_framework::native_power_manager_client::PowerWakeLock;
use std::sync::{Arc, Mutex, MutexGuard};

const TAG: &str = "ScreenUndimDetector";
const NAMESPACE: &str = "attention_manager_service";
const ENABLED: &str = "keep_screen_on_enabled";
const KEEP: &str = "keep_screen_on_for_millis";
const REQUIRED: &str = "undims_required";
const BETWEEN: &str = "max_duration_between_undims_millis";
extern "C" { fn native_power_undim_stats(outcome: i32, elapsed: i64, interaction: i64); }
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
struct State {
    current: i32,
    keep_enabled: bool,
    keep_millis: i64,
    required: i32,
    between_millis: i64,
    counter: i32,
    counter_started: i64,
    undim_time: i64,
    interaction_time: i64,
}
pub(in crate::native_power) struct ScreenUndimDetector {
    clock: crate::native_power::effects::Clock,
    state: Mutex<State>,
    config: Mutex<Option<SystemServerDeviceConfig>>,
    wake_lock: Mutex<Option<Arc<PowerWakeLock>>>,
}
impl ScreenUndimDetector {
    pub(in crate::native_power) fn new() -> Self {
        Self { clock: crate::native_power::effects::Clock,
            state: Mutex::new(State { current: 0, keep_enabled: false, keep_millis: 0,
                required: 0, between_millis: 0, counter: 0, counter_started: 0,
                undim_time: -1, interaction_time: -1 }),
            config: Mutex::new(None), wake_lock: Mutex::new(None) }
    }
    pub(in crate::native_power) fn system_ready(self: &Arc<Self>, context: NativeApplicationContext,
        config: SystemServerDeviceConfig, _handler: &Handler) -> Result<(), PowerError> {
        *lock(&self.config) = Some(config.clone());
        self.read_values()?;
        let owner = self.clone();
        let main = context.main_thread_handler().map_err(PowerError::Context)?;
        config.register_handler_namespace_listener(NAMESPACE, HandlerExecutor::new(&main),
            Arc::new(move |properties| {
                for key in properties.properties.keys() {
                    native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM,
                        TAG, &format!("onDeviceConfigChange; key={key}"));
                    if matches!(key.as_str(), ENABLED | KEEP | REQUIRED | BETWEEN) {
                        return owner.read_values().map_err(PowerError::into_callback_failure);
                    }
                    native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM,
                        TAG, &format!("Ignoring change on {key}"));
                }
                Ok(())
            })).map_err(PowerError::Context)?;
        // Original registration precedes PowerManager/newWakeLock. A later
        // construction failure does not remove the accepted listener.
        let manager = context.power_manager().map_err(PowerError::Context)?
            .ok_or_else(|| PowerError::NullPointer("ScreenUndimDetector PowerManager is null".into()))?;
        let wake_lock = Arc::new(manager.new_wake_lock(
            (crate::native_power::SCREEN_BRIGHT_WAKE_LOCK | crate::native_power::ON_AFTER_RELEASE) as i32,
            "UndimDetectorWakeLock").map_err(PowerError::Context)?);
        let retired = lock(&self.wake_lock).replace(wake_lock);
        drop(retired);
        Ok(())
    }
    fn read_values(&self) -> Result<(), PowerError> {
        let config = lock(&self.config).as_ref().cloned()
            .expect("systemReady assigns DeviceConfig before readValues");
        let enabled = config.get_boolean(NAMESPACE, ENABLED, true).map_err(PowerError::Context)?;
        lock(&self.state).keep_enabled = enabled;
        let keep = config.get_long(NAMESPACE, KEEP, 600_000).map_err(PowerError::Context)?;
        lock(&self.state).keep_millis = keep;
        let mut required = config.get_int(NAMESPACE, REQUIRED, 2).map_err(PowerError::Context)?;
        if !(1..=5).contains(&required) {
            native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM,
                TAG, &format!("Provided undimsRequired={required} is not allowed [1, 5]; using the default=2"));
            required = 2;
        }
        lock(&self.state).required = required;
        let between = config.get_long(NAMESPACE, BETWEEN, 300_000).map_err(PowerError::Context)?;
        lock(&self.state).between_millis = between;
        native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM, TAG,
            &format!("readValuesFromDeviceConfig():\nmKeepScreenOnForMillis={keep}\nmKeepScreenOnNotificationEnabled={enabled}\nmUndimsRequired={required}"));
        Ok(())
    }
    pub(in crate::native_power) fn record_screen_policy(&self, group: i32, policy: i32) -> Result<(), PowerError> {
        let previous = {
            let mut state = lock(&self.state);
            if group != crate::native_power::DEFAULT_DISPLAY_GROUP || policy == state.current { return Ok(()); }
            let previous = state.current;
            state.current = policy;
            if !state.keep_enabled { return Ok(()); }
            previous
        };
        match previous {
            2 => { // POLICY_DIM
                if policy == 3 { // POLICY_BRIGHT
                    let now = self.clock.elapsed_realtime_millis();
                    let expired = { let state = lock(&self.state);
                        now.wrapping_sub(state.counter_started) >= state.between_millis };
                    if expired { self.reset()?; }
                    let reached = {
                        let mut state = lock(&self.state);
                        if state.counter == 0 { state.counter_started = now; }
                        state.counter = state.counter.wrapping_add(1);
                        state.counter >= state.required
                    };
                    if reached {
                        self.reset()?;
                        let wake_lock = lock(&self.wake_lock).clone();
                        if let Some(wake_lock) = wake_lock {
                            lock(&self.state).undim_time = self.clock.elapsed_realtime_millis();
                            let keep = lock(&self.state).keep_millis;
                            wake_lock.acquire_with_timeout(keep).map_err(PowerError::Context)?;
                        }
                    }
                } else {
                    if policy == 0 || policy == 1 { self.check_and_log(2); }
                    self.reset()?;
                }
            }
            3 => { // POLICY_BRIGHT
                if policy == 0 || policy == 1 { self.check_and_log(1); }
                if policy != 2 { self.reset()?; }
            }
            _ => {},
        }
        Ok(())
    }
    fn reset(&self) -> Result<(), PowerError> {
        { let mut state = lock(&self.state); state.counter = 0; state.counter_started = 0; }
        let wake_lock = lock(&self.wake_lock).clone();
        if let Some(wake_lock) = wake_lock {
            if wake_lock.is_held() { wake_lock.release().map_err(PowerError::Context)?; }
        }
        Ok(())
    }
    pub(in crate::native_power) fn user_activity(&self, group: i32) {
        if group != crate::native_power::DEFAULT_DISPLAY { return; }
        let mut state = lock(&self.state);
        // Preserve the API-34 source's literal != 1 (not != -1).
        if state.undim_time != 1 && state.interaction_time == -1 {
            state.interaction_time = self.clock.elapsed_realtime_millis();
        }
    }
    fn check_and_log(&self, outcome: i32) {
        if lock(&self.state).undim_time == -1 { return; }
        let now = self.clock.elapsed_realtime_millis();
        let (elapsed, interaction) = {
            let state = lock(&self.state);
            (now.wrapping_sub(state.undim_time), if state.interaction_time != -1 {
                now.wrapping_sub(state.interaction_time) } else { -1 })
        };
        unsafe { native_power_undim_stats(outcome, elapsed, interaction); }
        let mut state = lock(&self.state);
        state.undim_time = -1;
        state.interaction_time = -1;
    }
}
