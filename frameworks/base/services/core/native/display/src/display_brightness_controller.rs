// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/display/brightness/DisplayBrightnessController.java
// Copyright (C) 2022 The Android Open Source Project

//! Original DisplayBrightnessController and its brightness strategies. One original mLock,
//! one BrightnessSetting, and the supplied DPC HandlerExecutor; no settings/value authority.
#![allow(missing_docs)]
use crate::display_service::{brightness_setting::{BrightnessSetting, BrightnessSettingListener},
    config_resources as r, display_device_config::{Result, resource}};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::{CallbackFailure, HandlerExecutor};
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex, MutexGuard};
pub type Changed = Arc<dyn Fn() -> Result<()> + Send + Sync>;
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(|e| e.into_inner()) }
fn valid(value: f32) -> bool { (0.0..=1.0).contains(&value) }

/// Original AutomaticBrightnessController's conversion methods, on that same controller.
/// The real controller must implement this view; there is no fallback mapper here.
pub trait AutomaticBrightnessConversions: Send + Sync {
    fn convert_to_nits(&self, brightness: f32) -> f32;
    fn convert_to_adjusted_nits(&self, brightness: f32) -> f32;
    fn convert_to_float_scale(&self, nits: f32) -> f32;
}
pub struct DisplayBrightnessState {
    pub brightness: f32, pub sdr_brightness: f32, pub reason: i32,
    pub reason_modifier: i32, pub strategy_name: &'static str,
}
struct StrategySelector {
    display_id: i32, allow_auto_while_dozing: bool,
    temporary: f32, follower: f32, previous: &'static str,
}
impl StrategySelector {
    fn new(context: &NativeApplicationContext, display_id: i32) -> Result<Self> {
        Ok(Self { display_id, temporary: f32::NAN, follower: f32::NAN,
            allow_auto_while_dozing: context.context_boolean_classified(r::CONFIG_ALLOWAUTOBRIGHTNESSWHILEDOZING).map_err(resource)?,
            previous: "InvalidBrightnessStrategy" })
    }
    fn select(&mut self, policy: i32, target_state: i32, doze: f32, boost: bool, override_value: f32)
        -> DisplayBrightnessState {
        // Original priority, including POLICY_DOZE rather than the target display state.
        let (reason, value, name) = if target_state == 1 { (5, -1.0, "ScreenOffBrightnessStrategy") }
            else if policy == 1 && !self.allow_auto_while_dozing { (2, doze, "DozeBrightnessStrategy") }
            else if valid(self.follower) { (10, self.follower, "FollowerBrightnessStrategy") }
            else if boost { (8, 1.0, "BoostBrightnessStrategy") }
            else if valid(override_value) { (6, override_value, "OverrideBrightnessStrategy") }
            else if valid(self.temporary) { (7, self.temporary, "TemporaryBrightnessStrategy") }
            else { (0, f32::NAN, "InvalidBrightnessStrategy") };
        if self.previous != name {
            native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "DisplayBrightnessStrategySelector",
                &format!("Changing the DisplayBrightnessStrategy from {} to{} for display {}", self.previous, name, self.display_id));
            self.previous = name;
        }
        DisplayBrightnessState { brightness: value, sdr_brightness: value, reason,
            reason_modifier: 0, strategy_name: name }
    }
}
struct State { current: f32, pending: f32, last_user: f32, selector: StrategySelector }
pub struct DisplayBrightnessController {
    monitor: Monitor, state: Mutex<State>, display_id: i32, default: f32,
    setting: Arc<BrightnessSetting>, changed: Changed, executor: HandlerExecutor,
    persist_nits: bool,
    listener: Mutex<Option<Arc<dyn BrightnessSettingListener>>>,
    automatic: Mutex<Option<Arc<dyn AutomaticBrightnessConversions>>>,
}
impl DisplayBrightnessController {
    pub fn new(context: &NativeApplicationContext, display_id: i32, default: f32,
        setting: Arc<BrightnessSetting>, changed: Changed, executor: HandlerExecutor) -> Result<Self> {
        let monitor = Monitor::new();
        let default = default.clamp(0.0, 1.0);
        let value = setting.brightness();
        let current = { let _guard = monitor.enter();
            (if value.is_nan() { default } else { value }).clamp(0.0, 1.0) };
        let selector = StrategySelector::new(context, display_id)?;
        let persist_nits = context.context_boolean_classified(r::CONFIG_PERSISTBRIGHTNESSNITSFORDEFAULTDISPLAY).map_err(resource)?;
        Ok(Self { monitor, state: Mutex::new(State { current, pending: f32::NAN, last_user: f32::NAN, selector }),
            display_id, default, setting, changed, executor, persist_nits,
            listener: Mutex::new(None), automatic: Mutex::new(None) })
    }
    pub fn update_brightness(&self, policy: i32, target_state: i32, doze: f32, boost: bool, override_value: f32) -> DisplayBrightnessState {
        let _guard = self.monitor.enter();
        lock(&self.state).selector.select(policy, target_state, doze, boost, override_value)
    }
    pub fn set_temporary(&self, value: f32) { let _guard = self.monitor.enter(); lock(&self.state).selector.temporary = value; }
    pub fn set_brightness_to_follow(&self, value: f32) { let _guard = self.monitor.enter(); lock(&self.state).selector.follower = value; }
    pub fn allow_auto_while_dozing(&self) -> bool { let _guard = self.monitor.enter(); lock(&self.state).selector.allow_auto_while_dozing }
    pub fn current(&self) -> f32 { let _guard = self.monitor.enter(); lock(&self.state).current }
    pub fn pending(&self) -> f32 { let _guard = self.monitor.enter(); lock(&self.state).pending }
    pub fn last_user(&self) -> f32 { let _guard = self.monitor.enter(); lock(&self.state).last_user }
    pub fn set_pending(&self, value: f32) { let _guard = self.monitor.enter(); lock(&self.state).pending = value; }
    pub fn set_and_notify_current(&self, value: f32) -> Result<()> {
        let changed = { let _guard = self.monitor.enter(); let mut state = lock(&self.state);
            let changed = state.current != value; if changed { state.current = value; } changed };
        if changed { self.notify()?; } Ok(())
    }
    pub fn update_user_set(&self) -> Result<bool> {
        { let _guard = self.monitor.enter(); let mut state = lock(&self.state);
            if !valid(state.pending) { return Ok(false); }
            if state.pending == state.current {
                state.pending = f32::NAN; state.selector.temporary = f32::NAN; return Ok(false);
            }
            state.current = state.pending; state.last_user = state.pending;
            state.pending = f32::NAN; state.selector.temporary = f32::NAN;
        }
        self.notify()?; Ok(true)
    }
    pub fn register_listener(&self, listener: Arc<dyn BrightnessSettingListener>) {
        let old = lock(&self.listener).replace(listener.clone()); drop(old);
        self.setting.register_listener(listener);
    }
    pub fn screen_brightness_setting(&self) -> f32 {
        let value = self.setting.brightness();
        let _guard = self.monitor.enter();
        (if value.is_nan() { self.default } else { value }).clamp(0.0, 1.0)
    }
    pub fn set_brightness(&self, value: f32) -> Result<()> {
        self.setting.set_brightness(value)?;
        if self.display_id == 0 && self.persist_nits {
            let nits = self.convert_to_nits(value);
            if nits >= 0.0 { self.setting.set_brightness_nits_for_default_display(nits); }
        }
        Ok(())
    }
    pub fn update_screen_brightness_setting(&self, value: f32) -> Result<()> {
        { let _guard = self.monitor.enter(); let mut state = lock(&self.state);
            if !valid(value) || value == state.current { return Ok(()); }
            state.current = value;
        }
        self.notify()?; self.set_brightness(value)
    }
    pub fn set_automatic_controller(&self, controller: Option<Arc<dyn AutomaticBrightnessConversions>>) -> Result<()> {
        let old = std::mem::replace(&mut *lock(&self.automatic), controller); drop(old);
        let mut current = f32::NAN;
        if self.display_id == 0 && self.persist_nits {
            let nits = self.setting.brightness_nits_for_default_display();
            if nits >= 0.0 {
                let value = self.convert_to_float_scale(nits);
                if valid(value) { self.setting.set_brightness(value)?; current = value; }
            }
        }
        if current.is_nan() { current = self.screen_brightness_setting(); }
        let _guard = self.monitor.enter(); lock(&self.state).current = current; Ok(())
    }
    pub fn convert_to_nits(&self, value: f32) -> f32 {
        let controller = lock(&self.automatic).clone(); controller.map_or(-1.0, |c| c.convert_to_nits(value))
    }
    pub fn convert_to_adjusted_nits(&self, value: f32) -> f32 {
        let controller = lock(&self.automatic).clone(); controller.map_or(-1.0, |c| c.convert_to_adjusted_nits(value))
    }
    pub fn convert_to_float_scale(&self, value: f32) -> f32 {
        let controller = lock(&self.automatic).clone(); controller.map_or(f32::NAN, |c| c.convert_to_float_scale(value))
    }
    pub fn stop(&self) {
        let listener = lock(&self.listener).clone();
        if let Some(listener) = listener { self.setting.unregister_listener(&listener); }
    }
    fn notify(&self) -> Result<()> {
        let changed = self.changed.clone();
        self.executor.execute_fallible(move || changed().map_err(CallbackFailure::from_boxed))?; Ok(())
    }
}
impl Drop for DisplayBrightnessController { fn drop(&mut self) { self.stop(); } }
